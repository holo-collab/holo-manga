// Windows native network stack (WinHTTP with HTTP/2) for desktop WASM extensions.
// Built into Windows (winhttp.dll); speaks HTTP/2 via Schannel so Cloudflare accepts
// browser-check clearance cookies instead of rejecting HTTP/1.1 clients.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <winhttp.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL
#define WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL 133
#endif
#ifndef WINHTTP_PROTOCOL_FLAG_HTTP2
#define WINHTTP_PROTOCOL_FLAG_HTTP2 0x1
#endif

typedef struct {
    int status;
    char *headers; // "name\nvalue\n" pairs
    uint8_t *body;
    size_t body_len;
    void *handle;
    char *error;
} hdn_result;

static char *dup_cstr(const char *s) {
    if (!s) s = "";
    size_t n = strlen(s);
    char *p = (char *)malloc(n + 1);
    if (p) memcpy(p, s, n + 1);
    return p;
}

static char *win_err(const char *what, DWORD code) {
    char buf[160];
    snprintf(buf, sizeof(buf), "%s (WinHTTP error %lu)", what, (unsigned long)code);
    return dup_cstr(buf);
}

static wchar_t *utf8_to_wide(const char *s) {
    if (!s) return NULL;
    int len = MultiByteToWideChar(CP_UTF8, 0, s, -1, NULL, 0);
    if (len <= 0) return NULL;
    wchar_t *w = (wchar_t *)malloc((size_t)len * sizeof(wchar_t));
    if (!w) return NULL;
    if (MultiByteToWideChar(CP_UTF8, 0, s, -1, w, len) <= 0) {
        free(w);
        return NULL;
    }
    return w;
}

static char *wide_to_utf8(const wchar_t *w, int wlen) {
    if (!w || wlen == 0) return dup_cstr("");
    int len = WideCharToMultiByte(CP_UTF8, 0, w, wlen, NULL, 0, NULL, NULL);
    if (len <= 0) return dup_cstr("");
    char *s = (char *)malloc((size_t)len + 1);
    if (!s) return NULL;
    int got = WideCharToMultiByte(CP_UTF8, 0, w, wlen, s, len, NULL, NULL);
    if (got < 0) got = 0;
    s[got] = '\0';
    return s;
}

typedef struct {
    char *buf;
    size_t len;
    size_t cap;
    int oom;
} hdn_buf;

static void buf_append_line(hdn_buf *b, const char *s, size_t n) {
    if (b->oom) return;
    if (b->len + n + 2 > b->cap) {
        size_t ncap = b->cap ? b->cap * 2 : 512;
        while (ncap < b->len + n + 2) ncap *= 2;
        char *nb = (char *)realloc(b->buf, ncap);
        if (!nb) {
            b->oom = 1;
            return;
        }
        b->buf = nb;
        b->cap = ncap;
    }
    for (size_t i = 0; i < n; i++) {
        char c = s[i];
        b->buf[b->len++] = (c == '\r' || c == '\n') ? ' ' : c;
    }
    b->buf[b->len++] = '\n';
    b->buf[b->len] = '\0';
}

int hdn_available(void) {
    return 1;
}

void hdn_send(const char *method, const char *url, const char *hdrs, const uint8_t *body, size_t blen, int timeout_s, size_t max_body, int proxy_port, hdn_result *out) {
    memset(out, 0, sizeof(*out));
    wchar_t *wmethod = utf8_to_wide(method);
    wchar_t *wurl = utf8_to_wide(url);
    if (!wmethod || !wurl) {
        free(wmethod);
        free(wurl);
        out->error = dup_cstr("bad address");
        return;
    }

    URL_COMPONENTS uc;
    memset(&uc, 0, sizeof(uc));
    uc.dwStructSize = sizeof(uc);
    uc.dwHostNameLength = (DWORD)-1;
    uc.dwUrlPathLength = (DWORD)-1;
    uc.dwExtraInfoLength = (DWORD)-1;
    if (!WinHttpCrackUrl(wurl, 0, 0, &uc) || !uc.lpszHostName || uc.dwHostNameLength == 0) {
        free(wmethod);
        free(wurl);
        out->error = dup_cstr("bad address");
        return;
    }

    wchar_t *whost = (wchar_t *)malloc(((size_t)uc.dwHostNameLength + 1) * sizeof(wchar_t));
    size_t path_len = (size_t)uc.dwUrlPathLength + (size_t)uc.dwExtraInfoLength;
    wchar_t *wpath = (wchar_t *)malloc((path_len + 2) * sizeof(wchar_t));
    if (!whost || !wpath) {
        free(whost);
        free(wpath);
        free(wmethod);
        free(wurl);
        out->error = dup_cstr("out of memory");
        return;
    }
    memcpy(whost, uc.lpszHostName, (size_t)uc.dwHostNameLength * sizeof(wchar_t));
    whost[uc.dwHostNameLength] = L'\0';
    if (path_len == 0) {
        wpath[0] = L'/';
        wpath[1] = L'\0';
    } else {
        size_t pos = 0;
        if (uc.lpszUrlPath && uc.dwUrlPathLength > 0) {
            memcpy(wpath + pos, uc.lpszUrlPath, (size_t)uc.dwUrlPathLength * sizeof(wchar_t));
            pos += uc.dwUrlPathLength;
        }
        if (uc.lpszExtraInfo && uc.dwExtraInfoLength > 0) {
            memcpy(wpath + pos, uc.lpszExtraInfo, (size_t)uc.dwExtraInfoLength * sizeof(wchar_t));
            pos += uc.dwExtraInfoLength;
        }
        wpath[pos] = L'\0';
    }

    HINTERNET hSession = NULL;
    HINTERNET hConnect = NULL;
    HINTERNET hRequest = NULL;

    wchar_t wproxy[64];
    DWORD access_type = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
    LPCWSTR proxy_name = WINHTTP_NO_PROXY_NAME;
    if (proxy_port > 0 && uc.nScheme == INTERNET_SCHEME_HTTPS) {
        swprintf(wproxy, 64, L"https=127.0.0.1:%d", proxy_port);
        access_type = WINHTTP_ACCESS_TYPE_NAMED_PROXY;
        proxy_name = wproxy;
    }

    hSession = WinHttpOpen(NULL, access_type, proxy_name, WINHTTP_NO_PROXY_BYPASS, 0);
    if (!hSession) {
        out->error = win_err("WinHttpOpen failed", GetLastError());
        goto cleanup;
    }

    int ms = (timeout_s > 0 ? timeout_s : 30) * 1000;
    WinHttpSetTimeouts(hSession, ms, ms, ms, ms);

    DWORD http2 = WINHTTP_PROTOCOL_FLAG_HTTP2;
    WinHttpSetOption(hSession, WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, &http2, sizeof(http2));

    hConnect = WinHttpConnect(hSession, whost, uc.nPort, 0);
    if (!hConnect) {
        out->error = win_err("WinHttpConnect failed", GetLastError());
        goto cleanup;
    }

    DWORD req_flags = (uc.nScheme == INTERNET_SCHEME_HTTPS) ? WINHTTP_FLAG_SECURE : 0;
    hRequest = WinHttpOpenRequest(hConnect, wmethod, wpath, NULL, WINHTTP_NO_REFERER, WINHTTP_DEFAULT_ACCEPT_TYPES, req_flags);
    if (!hRequest) {
        out->error = win_err("WinHttpOpenRequest failed", GetLastError());
        goto cleanup;
    }

    DWORD no_redir = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
    WinHttpSetOption(hRequest, WINHTTP_OPTION_REDIRECT_POLICY, &no_redir, sizeof(no_redir));
    DWORD disable = WINHTTP_DISABLE_COOKIES;
    WinHttpSetOption(hRequest, WINHTTP_OPTION_DISABLE_FEATURE, &disable, sizeof(disable));

    if (hdrs && *hdrs) {
        const char *p = hdrs;
        while (*p) {
            const char *nl1 = strchr(p, '\n');
            if (!nl1) break;
            const char *val = nl1 + 1;
            const char *nl2 = strchr(val, '\n');
            if (!nl2) break;
            size_t klen = (size_t)(nl1 - p);
            size_t vlen = (size_t)(nl2 - val);
            if (klen > 0) {
                size_t line_len = klen + 2 + vlen + 2;
                char *line = (char *)malloc(line_len + 1);
                if (line) {
                    memcpy(line, p, klen);
                    line[klen] = ':';
                    line[klen + 1] = ' ';
                    memcpy(line + klen + 2, val, vlen);
                    line[klen + 2 + vlen] = '\r';
                    line[klen + 3 + vlen] = '\n';
                    line[line_len] = '\0';
                    wchar_t *wline = utf8_to_wide(line);
                    if (wline) {
                        DWORD flags = WINHTTP_ADDREQ_FLAG_ADD;
                        if (_strnicmp(p, "user-agent", klen) == 0 && klen == 10) flags |= WINHTTP_ADDREQ_FLAG_REPLACE;
                        else if (_strnicmp(p, "cookie", klen) == 0 && klen == 6) flags |= WINHTTP_ADDREQ_FLAG_REPLACE;
                        else if (_strnicmp(p, "accept-encoding", klen) == 0 && klen == 15) flags |= WINHTTP_ADDREQ_FLAG_REPLACE;
                        else if (_strnicmp(p, "content-type", klen) == 0 && klen == 12) flags |= WINHTTP_ADDREQ_FLAG_REPLACE;
                        WinHttpAddRequestHeaders(hRequest, wline, (DWORD)-1L, flags);
                        free(wline);
                    }
                    free(line);
                }
            }
            p = nl2 + 1;
        }
    }

    if (!WinHttpSendRequest(
            hRequest,
            WINHTTP_NO_ADDITIONAL_HEADERS,
            0,
            blen > 0 ? (LPVOID)body : WINHTTP_NO_REQUEST_DATA,
            (DWORD)blen,
            (DWORD)blen,
            0)) {
        out->error = win_err("WinHttpSendRequest failed", GetLastError());
        goto cleanup;
    }

    if (!WinHttpReceiveResponse(hRequest, NULL)) {
        out->error = win_err("WinHttpReceiveResponse failed", GetLastError());
        goto cleanup;
    }

    DWORD status_code = 0;
    DWORD status_sz = sizeof(status_code);
    if (!WinHttpQueryHeaders(hRequest, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_HEADER_NAME_BY_INDEX, &status_code, &status_sz, WINHTTP_NO_HEADER_INDEX)) {
        out->error = win_err("WinHttpQueryHeaders(status) failed", GetLastError());
        goto cleanup;
    }
    out->status = (int)status_code;

    DWORD raw_sz = 0;
    WinHttpQueryHeaders(hRequest, WINHTTP_QUERY_RAW_HEADERS_CRLF, WINHTTP_HEADER_NAME_BY_INDEX, NULL, &raw_sz, WINHTTP_NO_HEADER_INDEX);
    hdn_buf hbuf = {0};
    if (raw_sz > 0) {
        wchar_t *wraw = (wchar_t *)malloc(raw_sz + sizeof(wchar_t));
        if (wraw && WinHttpQueryHeaders(hRequest, WINHTTP_QUERY_RAW_HEADERS_CRLF, WINHTTP_HEADER_NAME_BY_INDEX, wraw, &raw_sz, WINHTTP_NO_HEADER_INDEX)) {
            char *raw = wide_to_utf8(wraw, (int)(raw_sz / sizeof(wchar_t)));
            if (raw) {
                const char *cur = raw;
                // Skip HTTP status line
                const char *first_end = strstr(cur, "\r\n");
                if (first_end) cur = first_end + 2;
                while (*cur) {
                    const char *eol = strstr(cur, "\r\n");
                    size_t llen = eol ? (size_t)(eol - cur) : strlen(cur);
                    if (llen > 0) {
                        const char *colon = (const char *)memchr(cur, ':', llen);
                        if (colon && colon > cur) {
                            size_t klen = (size_t)(colon - cur);
                            const char *vstart = colon + 1;
                            size_t vlen = llen - klen - 1;
                            while (vlen > 0 && (*vstart == ' ' || *vstart == '\t')) {
                                vstart++;
                                vlen--;
                            }
                            buf_append_line(&hbuf, cur, klen);
                            buf_append_line(&hbuf, vstart, vlen);
                        }
                    }
                    if (!eol) break;
                    cur = eol + 2;
                }
                free(raw);
            }
        }
        free(wraw);
    }
    if (hbuf.oom) {
        free(hbuf.buf);
        out->error = dup_cstr("out of memory");
        goto cleanup;
    }
    out->headers = hbuf.buf ? hbuf.buf : dup_cstr("");

    if (_stricmp(method, "HEAD") != 0) {
        uint8_t *data = NULL;
        size_t len = 0;
        size_t cap = 0;
        for (;;) {
            DWORD avail = 0;
            if (!WinHttpQueryDataAvailable(hRequest, &avail)) {
                free(data);
                out->error = win_err("WinHttpQueryDataAvailable failed", GetLastError());
                goto cleanup;
            }
            if (avail == 0) break;
            if (len + avail > max_body) {
                free(data);
                out->error = dup_cstr("the answer is too large");
                goto cleanup;
            }
            if (len + avail > cap) {
                size_t ncap = cap ? cap * 2 : 16384;
                while (ncap < len + avail) ncap *= 2;
                uint8_t *nd = (uint8_t *)realloc(data, ncap);
                if (!nd) {
                    free(data);
                    out->error = dup_cstr("out of memory");
                    goto cleanup;
                }
                data = nd;
                cap = ncap;
            }
            DWORD got = 0;
            if (!WinHttpReadData(hRequest, data + len, avail, &got)) {
                free(data);
                out->error = win_err("WinHttpReadData failed", GetLastError());
                goto cleanup;
            }
            if (got == 0) break;
            len += got;
        }
        out->body = data;
        out->body_len = len;
        out->handle = data;
    }

cleanup:
    if (hRequest) WinHttpCloseHandle(hRequest);
    if (hConnect) WinHttpCloseHandle(hConnect);
    if (hSession) WinHttpCloseHandle(hSession);
    free(whost);
    free(wpath);
    free(wmethod);
    free(wurl);
}

void hdn_free(hdn_result *r) {
    free(r->headers);
    free(r->handle);
    free(r->error);
}
