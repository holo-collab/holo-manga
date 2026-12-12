/*
 * WinHTTP HTTP/2 HTTPS URLProtocol for FFmpeg on Windows.
 *
 * Replaces FFmpeg's built-in http.c-based `https` protocol on _WIN32 so HTTPS
 * streams (HLS manifests, AES keys, encrypted/fMP4 segments, MP4 Range requests)
 * negotiate TLS 1.3 + ALPN HTTP/2 via native WinHTTP (winhttp.dll).
 * Plain HTTP (http://localhost etc.) continues using FFmpeg's built-in http.c.
 */

#include "config.h"

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <winhttp.h>

#include <ctype.h>
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "libavutil/avstring.h"
#include "libavutil/bprint.h"
#include "libavutil/mem.h"
#include "libavutil/opt.h"
#include "libavutil/time.h"

#include "avformat.h"
#include "http.h"
#include "internal.h"
#include "url.h"
#include "version.h"

#ifndef WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL
#define WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL 133
#endif
#ifndef WINHTTP_OPTION_HTTP_PROTOCOL_USED
#define WINHTTP_OPTION_HTTP_PROTOCOL_USED 134
#endif
#ifndef WINHTTP_PROTOCOL_FLAG_HTTP2
#define WINHTTP_PROTOCOL_FLAG_HTTP2 0x1
#endif
#ifndef WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2
#define WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 0x00000800
#endif
#ifndef WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3
#define WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3 0x00002000
#endif
#ifndef WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
#define WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY 4
#endif

typedef struct WinHTTPContext {
    const AVClass *class;
    HINTERNET hConnect;
    HINTERNET hRequest;
    char cur_host[1024];
    int cur_port;
    uint64_t off;
    uint64_t end_off;
    uint64_t filesize;
    int eof;
    int seekable;
    int multiple_requests;
    int reconnect;
    int reconnect_at_eof;
    int reconnect_on_network_error;
    int reconnect_streamed;
    int reconnect_delay_max;
    int reconnect_max_retries;
    int reconnect_delay_total_max;
    int respect_retry_after;
    int icy;
    int chunked_post;
    int send_expect_100;
    int short_seek_size;
    int listen;
    int reply_code;
    int64_t timeout;
    char *uri;
    char *location;
    char *headers;
    char *user_agent;
    char *referer;
    char *cookies;
    char *mime_type;
    char *http_version;
    char *method;
    char *http_proxy;
    char *content_type;
    char *reconnect_on_http_error;
    char *icy_metadata_headers;
    char *icy_metadata_packet;
    char *resource;
    uint8_t *post_data;
    int post_datalen;
    AVDictionary *metadata;
} WinHTTPContext;

#define OFFSET(x) offsetof(WinHTTPContext, x)
#define D AV_OPT_FLAG_DECODING_PARAM
#define E AV_OPT_FLAG_ENCODING_PARAM
#define DEFAULT_USER_AGENT "Lavf/" AV_STRINGIFY(LIBAVFORMAT_VERSION)

static const AVOption winhttp_options[] = {
    { "seekable", "control seekability of connection", OFFSET(seekable), AV_OPT_TYPE_BOOL, { .i64 = -1 }, -1, 1, D },
    { "chunked_post", "use chunked transfer-encoding for posts", OFFSET(chunked_post), AV_OPT_TYPE_BOOL, { .i64 = 1 }, 0, 1, E },
    { "http_proxy", "set HTTP proxy to tunnel through", OFFSET(http_proxy), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, D | E },
    { "headers", "set custom HTTP headers, can override built in default headers", OFFSET(headers), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, D | E },
    { "content_type", "set a specific content type for the POST messages", OFFSET(content_type), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, D | E },
    { "user_agent", "override User-Agent header", OFFSET(user_agent), AV_OPT_TYPE_STRING, { .str = DEFAULT_USER_AGENT }, 0, 0, D },
    { "referer", "override referer header", OFFSET(referer), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, D },
    { "multiple_requests", "use persistent connections", OFFSET(multiple_requests), AV_OPT_TYPE_BOOL, { .i64 = 0 }, 0, 1, D | E },
    { "post_data", "set custom HTTP post data", OFFSET(post_data), AV_OPT_TYPE_BINARY, .flags = D | E },
    { "mime_type", "export the MIME type", OFFSET(mime_type), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, AV_OPT_FLAG_EXPORT | AV_OPT_FLAG_READONLY },
    { "http_version", "export the http response version", OFFSET(http_version), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, AV_OPT_FLAG_EXPORT | AV_OPT_FLAG_READONLY },
    { "cookies", "set cookies to be sent in applicable future requests", OFFSET(cookies), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, D },
    { "icy", "request ICY metadata", OFFSET(icy), AV_OPT_TYPE_BOOL, { .i64 = 1 }, 0, 1, D },
    { "icy_metadata_headers", "return ICY metadata headers", OFFSET(icy_metadata_headers), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, AV_OPT_FLAG_EXPORT },
    { "icy_metadata_packet", "return current ICY metadata packet", OFFSET(icy_metadata_packet), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, AV_OPT_FLAG_EXPORT },
    { "metadata", "metadata read from the bitstream", OFFSET(metadata), AV_OPT_TYPE_DICT, {0}, 0, 0, AV_OPT_FLAG_EXPORT },
    { "send_expect_100", "Force sending an Expect: 100-continue header for POST", OFFSET(send_expect_100), AV_OPT_TYPE_BOOL, { .i64 = -1 }, -1, 1, E },
    { "location", "The actual location of the data received", OFFSET(location), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, D | E },
    { "offset", "initial byte offset", OFFSET(off), AV_OPT_TYPE_INT64, { .i64 = 0 }, 0, INT64_MAX, D },
    { "end_offset", "try to limit the request to bytes preceding this offset", OFFSET(end_off), AV_OPT_TYPE_INT64, { .i64 = 0 }, 0, INT64_MAX, D },
    { "method", "Override the HTTP method or set the expected HTTP method from a client", OFFSET(method), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, D | E },
    { "reconnect", "auto reconnect after disconnect before EOF", OFFSET(reconnect), AV_OPT_TYPE_BOOL, { .i64 = 0 }, 0, 1, D },
    { "reconnect_at_eof", "auto reconnect at EOF", OFFSET(reconnect_at_eof), AV_OPT_TYPE_BOOL, { .i64 = 0 }, 0, 1, D },
    { "reconnect_on_network_error", "auto reconnect in case of tcp/tls error during connect", OFFSET(reconnect_on_network_error), AV_OPT_TYPE_BOOL, { .i64 = 0 }, 0, 1, D },
    { "reconnect_on_http_error", "list of http status codes to reconnect on", OFFSET(reconnect_on_http_error), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, D },
    { "reconnect_streamed", "auto reconnect streamed / non seekable streams", OFFSET(reconnect_streamed), AV_OPT_TYPE_BOOL, { .i64 = 0 }, 0, 1, D },
    { "reconnect_delay_max", "max reconnect delay in seconds after which to give up", OFFSET(reconnect_delay_max), AV_OPT_TYPE_INT, { .i64 = 120 }, 0, UINT_MAX / 1000 / 1000, D },
    { "reconnect_max_retries", "the max number of times to retry a connection", OFFSET(reconnect_max_retries), AV_OPT_TYPE_INT, { .i64 = -1 }, -1, INT_MAX, D },
    { "reconnect_delay_total_max", "max total reconnect delay in seconds after which to give up", OFFSET(reconnect_delay_total_max), AV_OPT_TYPE_INT, { .i64 = 256 }, 0, UINT_MAX / 1000 / 1000, D },
    { "respect_retry_after", "respect the Retry-After header when retrying connections", OFFSET(respect_retry_after), AV_OPT_TYPE_BOOL, { .i64 = 1 }, 0, 1, D },
    { "listen", "listen on HTTP", OFFSET(listen), AV_OPT_TYPE_INT, { .i64 = 0 }, 0, 2, D | E },
    { "resource", "The resource requested by a client", OFFSET(resource), AV_OPT_TYPE_STRING, { .str = NULL }, 0, 0, E },
    { "reply_code", "The http status code to return to a client", OFFSET(reply_code), AV_OPT_TYPE_INT, { .i64 = 200 }, INT_MIN, 599, E },
    { "short_seek_size", "Threshold to favor readahead over seek.", OFFSET(short_seek_size), AV_OPT_TYPE_INT, { .i64 = 0 }, 0, INT_MAX, D },
    { "timeout", "Timeout for IO operations (in microseconds)", OFFSET(timeout), AV_OPT_TYPE_INT64, { .i64 = 0 }, 0, INT64_MAX, D | E },
    { NULL }
};

static const AVClass winhttp_https_class = {
    .class_name = "https",
    .item_name  = av_default_item_name,
    .option     = winhttp_options,
    .version    = LIBAVUTIL_VERSION_INT,
};

static INIT_ONCE g_session_once = INIT_ONCE_STATIC_INIT;
static HINTERNET g_session = NULL;

static BOOL CALLBACK init_winhttp_session_cb(PINIT_ONCE once, PVOID param, PVOID *ctx)
{
    HINTERNET s;
    DWORD http2, tls, redir;
    (void)once;
    (void)param;
    (void)ctx;

    s = WinHttpOpen(L"Mozilla/5.0",
                    WINHTTP_ACCESS_TYPE_NO_PROXY,
                    WINHTTP_NO_PROXY_NAME,
                    WINHTTP_NO_PROXY_BYPASS,
                    0);
    if (!s)
        return FALSE;

    http2 = WINHTTP_PROTOCOL_FLAG_HTTP2;
    WinHttpSetOption(s, WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, &http2, sizeof(http2));

    tls = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
    if (!WinHttpSetOption(s, WINHTTP_OPTION_SECURE_PROTOCOLS, &tls, sizeof(tls))) {
        tls = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
        WinHttpSetOption(s, WINHTTP_OPTION_SECURE_PROTOCOLS, &tls, sizeof(tls));
    }

    redir = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
    WinHttpSetOption(s, WINHTTP_OPTION_REDIRECT_POLICY, &redir, sizeof(redir));

    g_session = s;
    return TRUE;
}

static HINTERNET get_winhttp_session(void)
{
    InitOnceExecuteOnce(&g_session_once, init_winhttp_session_cb, NULL, NULL);
    return g_session;
}

static LPWSTR utf8_to_wide_alloc(const char *str)
{
    int len;
    LPWSTR w;
    if (!str)
        return NULL;
    len = MultiByteToWideChar(CP_UTF8, 0, str, -1, NULL, 0);
    if (len <= 0)
        return NULL;
    w = av_calloc((size_t)len, sizeof(WCHAR));
    if (!w)
        return NULL;
    if (MultiByteToWideChar(CP_UTF8, 0, str, -1, w, len) <= 0) {
        av_free(w);
        return NULL;
    }
    return w;
}

static char *wide_to_utf8_alloc(LPCWSTR w)
{
    int len;
    char *s;
    if (!w)
        return NULL;
    len = WideCharToMultiByte(CP_UTF8, 0, w, -1, NULL, 0, NULL, NULL);
    if (len <= 0)
        return NULL;
    s = av_mallocz((size_t)len);
    if (!s)
        return NULL;
    if (WideCharToMultiByte(CP_UTF8, 0, w, -1, s, len, NULL, NULL) <= 0) {
        av_free(s);
        return NULL;
    }
    return s;
}

static int compute_timeout_ms(URLContext *h, WinHTTPContext *s)
{
    int64_t us = h->rw_timeout > 0 ? h->rw_timeout : s->timeout;
    int64_t ms;
    if (us <= 0)
        return 15000;
    ms = us / 1000;
    if (ms < 2000)
        ms = 2000;
    if (ms > 60000)
        ms = 60000;
    return (int)ms;
}

static void add_wide_header(HINTERNET req, const char *utf8_line)
{
    LPWSTR w = utf8_to_wide_alloc(utf8_line);
    if (!w)
        return;
    WinHttpAddRequestHeaders(req, w, (DWORD)-1,
                             WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE);
    av_free(w);
}

static void add_kv_header(HINTERNET req, const char *name, const char *val)
{
    size_t nlen;
    char *line;
    if (!name || !*name || !val)
        return;
    nlen = strlen(name) + strlen(val) + 4;
    line = av_malloc(nlen);
    if (!line)
        return;
    snprintf(line, nlen, "%s: %s", name, val);
    add_wide_header(req, line);
    av_free(line);
}

static void apply_request_headers(HINTERNET req, WinHTTPContext *s,
                                  uint64_t start_off, uint64_t end_off)
{
    int has_ua = 0;
    int has_ref = 0;
    int has_cookie = 0;
    int has_range = 0;
    int has_accept = 0;

    if (s->headers && *s->headers) {
        const char *p = s->headers;
        while (*p) {
            const char *eol = strpbrk(p, "\r\n");
            size_t len = eol ? (size_t)(eol - p) : strlen(p);
            if (len > 0) {
                char *line = av_malloc(len + 1);
                if (line) {
                    char *colon;
                    memcpy(line, p, len);
                    line[len] = '\0';
                    colon = strchr(line, ':');
                    if (colon && colon > line) {
                        size_t klen = (size_t)(colon - line);
                        int skip = 0;
                        while (klen > 0 && (line[klen - 1] == ' ' || line[klen - 1] == '\t'))
                            klen--;
                        if ((klen == 4 && !av_strncasecmp(line, "Host", 4)) ||
                            (klen == 10 && !av_strncasecmp(line, "Connection", 10)) ||
                            (klen == 17 && !av_strncasecmp(line, "Transfer-Encoding", 17)) ||
                            (klen == 14 && !av_strncasecmp(line, "Content-Length", 14)) ||
                            (klen == 15 && !av_strncasecmp(line, "Accept-Encoding", 15))) {
                            skip = 1;
                        }
                        if (!skip) {
                            if (klen == 10 && !av_strncasecmp(line, "User-Agent", 10))
                                has_ua = 1;
                            else if (klen == 7 && !av_strncasecmp(line, "Referer", 7))
                                has_ref = 1;
                            else if (klen == 6 && !av_strncasecmp(line, "Cookie", 6))
                                has_cookie = 1;
                            else if (klen == 5 && !av_strncasecmp(line, "Range", 5))
                                has_range = 1;
                            else if (klen == 6 && !av_strncasecmp(line, "Accept", 6))
                                has_accept = 1;
                            add_wide_header(req, line);
                        }
                    }
                    av_free(line);
                }
            }
            if (!eol)
                break;
            p = eol;
            while (*p == '\r' || *p == '\n')
                p++;
        }
    }

    if (!has_accept)
        add_wide_header(req, "Accept: */*");

    if (!has_ua && s->user_agent && *s->user_agent)
        add_kv_header(req, "User-Agent", s->user_agent);

    if (!has_ref && s->referer && *s->referer)
        add_kv_header(req, "Referer", s->referer);

    if (!has_cookie && s->cookies && *s->cookies) {
        AVBPrint bp;
        const char *p = s->cookies;
        int first = 1;
        av_bprint_init(&bp, 0, AV_BPRINT_SIZE_UNLIMITED);
        while (*p) {
            const char *eol = strpbrk(p, "\r\n");
            size_t len = eol ? (size_t)(eol - p) : strlen(p);
            const char *semi = memchr(p, ';', len);
            size_t kv_len = semi ? (size_t)(semi - p) : len;
            while (kv_len > 0 && (*p == ' ' || *p == '\t')) {
                p++;
                kv_len--;
            }
            while (kv_len > 0 && (p[kv_len - 1] == ' ' || p[kv_len - 1] == '\t'))
                kv_len--;
            if (kv_len > 0 && memchr(p, '=', kv_len)) {
                if (!first)
                    av_bprintf(&bp, "; ");
                av_bprint_append_data(&bp, p, (unsigned)kv_len);
                first = 0;
            }
            if (!eol)
                break;
            p = eol;
            while (*p == '\r' || *p == '\n')
                p++;
        }
        if (bp.len > 0 && av_bprint_is_complete(&bp))
            add_kv_header(req, "Cookie", bp.str);
        av_bprint_finalize(&bp, NULL);
    }

    if (!has_range && (start_off > 0 || end_off > 0)) {
        char rbuf[96];
        if (end_off > start_off)
            snprintf(rbuf, sizeof(rbuf), "bytes=%" PRIu64 "-%" PRIu64, start_off, end_off - 1);
        else
            snprintf(rbuf, sizeof(rbuf), "bytes=%" PRIu64 "-", start_off);
        add_kv_header(req, "Range", rbuf);
    }
}

static char *query_header_utf8(HINTERNET req, DWORD query_id, DWORD *index)
{
    DWORD sz = 0;
    LPWSTR w;
    char *out = NULL;
    WinHttpQueryHeaders(req, query_id, WINHTTP_HEADER_NAME_BY_INDEX, NULL, &sz, index);
    if (GetLastError() != ERROR_INSUFFICIENT_BUFFER || sz == 0)
        return NULL;
    w = av_mallocz(sz + sizeof(WCHAR));
    if (!w)
        return NULL;
    if (WinHttpQueryHeaders(req, query_id, WINHTTP_HEADER_NAME_BY_INDEX, w, &sz, index))
        out = wide_to_utf8_alloc(w);
    av_free(w);
    return out;
}

static void capture_response_metadata(URLContext *h, WinHTTPContext *s, DWORD status, uint64_t start_off)
{
    DWORD url_sz = 0;
    DWORD idx = 0;
    DWORD proto_used = 0;
    DWORD proto_sz = sizeof(proto_used);
    char *ct, *cr, *ar;
    int accept_ranges = 0;
    AVBPrint cbp;

    WinHttpQueryOption(s->hRequest, WINHTTP_OPTION_URL, NULL, &url_sz);
    if (GetLastError() == ERROR_INSUFFICIENT_BUFFER && url_sz > 0) {
        LPWSTR uw = av_mallocz(url_sz + sizeof(WCHAR));
        if (uw) {
            if (WinHttpQueryOption(s->hRequest, WINHTTP_OPTION_URL, uw, &url_sz)) {
                char *u8 = wide_to_utf8_alloc(uw);
                if (u8) {
                    av_freep(&s->location);
                    s->location = u8;
                }
            }
            av_free(uw);
        }
    }

    ct = query_header_utf8(s->hRequest, WINHTTP_QUERY_CONTENT_TYPE, &idx);
    if (ct) {
        av_freep(&s->mime_type);
        s->mime_type = ct;
    }

    av_freep(&s->http_version);
    if (WinHttpQueryOption(s->hRequest, WINHTTP_OPTION_HTTP_PROTOCOL_USED, &proto_used, &proto_sz) &&
        (proto_used & WINHTTP_PROTOCOL_FLAG_HTTP2)) {
        s->http_version = av_strdup("2.0");
    } else {
        char *ver;
        idx = 0;
        ver = query_header_utf8(s->hRequest, WINHTTP_QUERY_VERSION, &idx);
        if (ver && av_strstart(ver, "HTTP/", NULL)) {
            s->http_version = av_strdup(ver + 5);
            av_free(ver);
        } else {
            av_free(ver);
            s->http_version = av_strdup("1.1");
        }
    }

    s->filesize = UINT64_MAX;
    idx = 0;
    cr = query_header_utf8(s->hRequest, WINHTTP_QUERY_CONTENT_RANGE, &idx);
    if (cr) {
        const char *slash = strchr(cr, '/');
        if (slash && slash[1] && slash[1] != '*')
            s->filesize = strtoull(slash + 1, NULL, 10);
        av_free(cr);
    }
    if (s->filesize == UINT64_MAX) {
        char *cl;
        idx = 0;
        cl = query_header_utf8(s->hRequest, WINHTTP_QUERY_CONTENT_LENGTH, &idx);
        if (cl) {
            uint64_t len = strtoull(cl, NULL, 10);
            s->filesize = start_off + len;
            av_free(cl);
        }
    }

    idx = 0;
    ar = query_header_utf8(s->hRequest, WINHTTP_QUERY_ACCEPT_RANGES, &idx);
    if (ar) {
        if (!av_strcasecmp(ar, "bytes"))
            accept_ranges = 1;
        av_free(ar);
    }

    if (s->seekable == 0) {
        h->is_streamed = 1;
    } else if (s->seekable == 1 || status == 206 || accept_ranges) {
        h->is_streamed = 0;
    } else {
        h->is_streamed = 1;
    }

    av_bprint_init(&cbp, 0, AV_BPRINT_SIZE_UNLIMITED);
    idx = 0;
    for (;;) {
        DWORD next_idx = idx;
        char *sc = query_header_utf8(s->hRequest, WINHTTP_QUERY_SET_COOKIE, &next_idx);
        if (!sc)
            break;
        if (cbp.len > 0)
            av_bprintf(&cbp, "\n");
        av_bprintf(&cbp, "%s", sc);
        av_free(sc);
        idx = next_idx;
    }
    if (cbp.len > 0 && av_bprint_is_complete(&cbp)) {
        av_freep(&s->cookies);
        s->cookies = av_strdup(cbp.str);
    }
    av_bprint_finalize(&cbp, NULL);
}

static int winhttp_send_request(URLContext *h, const char *uri,
                                uint64_t start_off, uint64_t end_off)
{
    WinHTTPContext *s = h->priv_data;
    HINTERNET session = get_winhttp_session();
    char proto[16], host[1024], pathbuf[8192];
    int port = -1;
    int secure;
    const char *path;
    int timeout_ms;
    int conn_attempt;

    if (!session) {
        av_log(h, AV_LOG_ERROR, "WinHttpOpen failed (%lu)\n", (unsigned long)GetLastError());
        return AVERROR(EIO);
    }

    if (ff_check_interrupt(&h->interrupt_callback))
        return AVERROR_EXIT;

    av_url_split(proto, sizeof(proto), NULL, 0, host, sizeof(host), &port,
                 pathbuf, sizeof(pathbuf), uri);
    secure = av_strcasecmp(proto, "http") != 0;
    if (port <= 0)
        port = secure ? 443 : 80;
    path = pathbuf[0] ? pathbuf : "/";

    timeout_ms = compute_timeout_ms(h, s);

    for (conn_attempt = 0; conn_attempt < 2; conn_attempt++) {
        const char *method;
        LPWSTR method_w, path_w;
        DWORD http2, redir, status, status_sz;
        BOOL ok;

        if (ff_check_interrupt(&h->interrupt_callback))
            return AVERROR_EXIT;

        if (conn_attempt > 0 || !s->hConnect ||
            av_strcasecmp(s->cur_host, host) != 0 || s->cur_port != port) {
            LPWSTR host_w;
            if (s->hRequest) {
                WinHttpCloseHandle(s->hRequest);
                s->hRequest = NULL;
            }
            if (s->hConnect) {
                WinHttpCloseHandle(s->hConnect);
                s->hConnect = NULL;
            }
            host_w = utf8_to_wide_alloc(host);
            if (!host_w)
                return AVERROR(ENOMEM);
            s->hConnect = WinHttpConnect(session, host_w, (INTERNET_PORT)port, 0);
            av_free(host_w);
            if (!s->hConnect) {
                av_log(h, AV_LOG_ERROR, "WinHttpConnect(%s:%d) failed (%lu)\n",
                       host, port, (unsigned long)GetLastError());
                return AVERROR(EIO);
            }
            av_strlcpy(s->cur_host, host, sizeof(s->cur_host));
            s->cur_port = port;
        }

        if (s->hRequest) {
            WinHttpCloseHandle(s->hRequest);
            s->hRequest = NULL;
        }

        method = (s->method && *s->method) ? s->method : "GET";
        method_w = utf8_to_wide_alloc(method);
        path_w = utf8_to_wide_alloc(path);
        if (!method_w || !path_w) {
            av_free(method_w);
            av_free(path_w);
            return AVERROR(ENOMEM);
        }
        s->hRequest = WinHttpOpenRequest(s->hConnect, method_w, path_w, NULL,
                                         WINHTTP_NO_REFERER, WINHTTP_DEFAULT_ACCEPT_TYPES,
                                         secure ? WINHTTP_FLAG_SECURE : 0);
        av_free(method_w);
        av_free(path_w);
        if (!s->hRequest) {
            av_log(h, AV_LOG_ERROR, "WinHttpOpenRequest failed (%lu)\n", (unsigned long)GetLastError());
            return AVERROR(EIO);
        }

        WinHttpSetTimeouts(s->hRequest, timeout_ms, timeout_ms, timeout_ms, timeout_ms);

        http2 = WINHTTP_PROTOCOL_FLAG_HTTP2;
        WinHttpSetOption(s->hRequest, WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, &http2, sizeof(http2));

        redir = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
        WinHttpSetOption(s->hRequest, WINHTTP_OPTION_REDIRECT_POLICY, &redir, sizeof(redir));

        apply_request_headers(s->hRequest, s, start_off, end_off);

        ok = WinHttpSendRequest(s->hRequest, WINHTTP_NO_ADDITIONAL_HEADERS, 0,
                                WINHTTP_NO_REQUEST_DATA, 0, 0, 0);
        if (!ok) {
            DWORD err = GetLastError();
            if ((err == ERROR_WINHTTP_CONNECTION_ERROR || err == ERROR_WINHTTP_CANNOT_CONNECT) &&
                conn_attempt == 0) {
                continue;
            }
            av_log(h, AV_LOG_ERROR, "WinHttpSendRequest(%s) failed (%lu)\n",
                   host, (unsigned long)err);
            WinHttpCloseHandle(s->hRequest);
            s->hRequest = NULL;
            return (err == ERROR_WINHTTP_TIMEOUT) ? AVERROR(ETIMEDOUT) : AVERROR(EIO);
        }

        if (ff_check_interrupt(&h->interrupt_callback)) {
            WinHttpCloseHandle(s->hRequest);
            s->hRequest = NULL;
            return AVERROR_EXIT;
        }
        ok = WinHttpReceiveResponse(s->hRequest, NULL);
        if (!ok) {
            DWORD err = GetLastError();
            if (err == ERROR_WINHTTP_CONNECTION_ERROR && conn_attempt == 0) {
                WinHttpCloseHandle(s->hRequest);
                s->hRequest = NULL;
                continue;
            }
            av_log(h, AV_LOG_ERROR, "WinHttpReceiveResponse(%s) failed (%lu)\n",
                   host, (unsigned long)err);
            WinHttpCloseHandle(s->hRequest);
            s->hRequest = NULL;
            return (err == ERROR_WINHTTP_TIMEOUT) ? AVERROR(ETIMEDOUT) : AVERROR(EIO);
        }

        status = 0;
        status_sz = sizeof(status);
        if (!WinHttpQueryHeaders(s->hRequest,
                                 WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                                 WINHTTP_HEADER_NAME_BY_INDEX,
                                 &status, &status_sz, WINHTTP_NO_HEADER_INDEX)) {
            av_log(h, AV_LOG_ERROR, "WinHttpQueryHeaders status failed (%lu)\n",
                   (unsigned long)GetLastError());
            WinHttpCloseHandle(s->hRequest);
            s->hRequest = NULL;
            return AVERROR(EIO);
        }

        if (status >= 400) {
            av_log(h, AV_LOG_ERROR, "HTTP error %lu %s\n", (unsigned long)status, uri);
            WinHttpCloseHandle(s->hRequest);
            s->hRequest = NULL;
            return ff_http_averror((int)status, AVERROR(EIO));
        }

        capture_response_metadata(h, s, status, start_off);
        s->off = start_off;
        s->eof = 0;
        return 0;
    }

    return AVERROR(EIO);
}

static int winhttp_open(URLContext *h, const char *uri, int flags, AVDictionary **options)
{
    WinHTTPContext *s = h->priv_data;
    int ret;
    (void)flags;

    if (s->seekable == 1)
        h->is_streamed = 0;
    else
        h->is_streamed = 1;

    if (options && *options) {
        if ((ret = av_opt_set_dict(s, options)) < 0)
            return ret;
    }

    av_freep(&s->uri);
    av_freep(&s->location);
    s->uri = av_strdup(uri);
    s->location = av_strdup(uri);
    if (!s->uri || !s->location)
        return AVERROR(ENOMEM);

    s->filesize = UINT64_MAX;
    s->eof = 0;
    return winhttp_send_request(h, uri, s->off, s->end_off);
}

static int winhttp_read(URLContext *h, uint8_t *buf, int size)
{
    WinHTTPContext *s = h->priv_data;
    int reconnects = 0;

    if (s->eof)
        return AVERROR_EOF;
    if (!s->hRequest)
        return AVERROR(EIO);

    for (;;) {
        DWORD avail = 0;
        DWORD want;
        DWORD got = 0;

        if (ff_check_interrupt(&h->interrupt_callback))
            return AVERROR_EXIT;

        if (!WinHttpQueryDataAvailable(s->hRequest, &avail)) {
            DWORD err = GetLastError();
            if (reconnects < 3 && s->reconnect && (s->reconnect_streamed || !h->is_streamed)) {
                const char *target = s->location ? s->location : s->uri;
                reconnects++;
                if (s->hRequest) {
                    WinHttpCloseHandle(s->hRequest);
                    s->hRequest = NULL;
                }
                if (s->hConnect) {
                    WinHttpCloseHandle(s->hConnect);
                    s->hConnect = NULL;
                }
                av_usleep(250 * 1000);
                if (ff_check_interrupt(&h->interrupt_callback))
                    return AVERROR_EXIT;
                if (winhttp_send_request(h, target, s->off, s->end_off) == 0)
                    continue;
            }
            av_log(h, AV_LOG_ERROR, "WinHttpQueryDataAvailable failed (%lu)\n", (unsigned long)err);
            return (err == ERROR_WINHTTP_TIMEOUT) ? AVERROR(ETIMEDOUT) : AVERROR(EIO);
        }

        if (avail == 0) {
            s->eof = 1;
            return AVERROR_EOF;
        }

        want = (DWORD)size;
        if (avail < want)
            want = avail;
        if (!WinHttpReadData(s->hRequest, buf, want, &got)) {
            DWORD err = GetLastError();
            if (reconnects < 3 && s->reconnect && (s->reconnect_streamed || !h->is_streamed)) {
                const char *target = s->location ? s->location : s->uri;
                reconnects++;
                if (s->hRequest) {
                    WinHttpCloseHandle(s->hRequest);
                    s->hRequest = NULL;
                }
                if (s->hConnect) {
                    WinHttpCloseHandle(s->hConnect);
                    s->hConnect = NULL;
                }
                av_usleep(250 * 1000);
                if (ff_check_interrupt(&h->interrupt_callback))
                    return AVERROR_EXIT;
                if (winhttp_send_request(h, target, s->off, s->end_off) == 0)
                    continue;
            }
            av_log(h, AV_LOG_ERROR, "WinHttpReadData failed (%lu)\n", (unsigned long)err);
            return (err == ERROR_WINHTTP_TIMEOUT) ? AVERROR(ETIMEDOUT) : AVERROR(EIO);
        }

        if (got == 0) {
            s->eof = 1;
            return AVERROR_EOF;
        }

        s->off += got;
        return (int)got;
    }
}

static int64_t winhttp_seek(URLContext *h, int64_t off, int whence)
{
    WinHTTPContext *s = h->priv_data;
    int64_t target;
    const char *uri;
    int r;

    if (whence == AVSEEK_SIZE)
        return (s->filesize != UINT64_MAX) ? (int64_t)s->filesize : AVERROR(ENOSYS);

    switch (whence) {
    case SEEK_SET:
        target = off;
        break;
    case SEEK_CUR:
        target = (int64_t)s->off + off;
        break;
    case SEEK_END:
        if (s->filesize == UINT64_MAX)
            return AVERROR(ENOSYS);
        target = (int64_t)s->filesize + off;
        break;
    default:
        return AVERROR(EINVAL);
    }

    if (target < 0)
        return AVERROR(EINVAL);
    if (target == (int64_t)s->off)
        return target;

    if (target > (int64_t)s->off && (uint64_t)(target - (int64_t)s->off) <= 65536 && s->hRequest && !s->eof) {
        uint8_t scratch[4096];
        while ((int64_t)s->off < target) {
            int step = (int)FFMIN((int64_t)sizeof(scratch), target - (int64_t)s->off);
            int rd = winhttp_read(h, scratch, step);
            if (rd <= 0)
                break;
        }
        if ((int64_t)s->off == target)
            return target;
    }

    uri = s->location ? s->location : s->uri;
    r = winhttp_send_request(h, uri, (uint64_t)target, s->end_off);
    if (r < 0)
        return r;
    return (int64_t)s->off;
}

static int winhttp_close(URLContext *h)
{
    WinHTTPContext *s = h->priv_data;
    if (s->hRequest) {
        WinHttpCloseHandle(s->hRequest);
        s->hRequest = NULL;
    }
    if (s->hConnect) {
        WinHttpCloseHandle(s->hConnect);
        s->hConnect = NULL;
    }
    av_freep(&s->uri);
    av_freep(&s->location);
    av_freep(&s->headers);
    av_freep(&s->user_agent);
    av_freep(&s->referer);
    av_freep(&s->cookies);
    av_freep(&s->mime_type);
    av_freep(&s->http_version);
    av_freep(&s->method);
    av_freep(&s->http_proxy);
    av_freep(&s->content_type);
    av_freep(&s->reconnect_on_http_error);
    av_freep(&s->icy_metadata_headers);
    av_freep(&s->icy_metadata_packet);
    av_freep(&s->resource);
    av_freep(&s->post_data);
    av_dict_free(&s->metadata);
    return 0;
}

static int winhttp_get_short_seek(URLContext *h)
{
    WinHTTPContext *s = h->priv_data;
    return (s->short_seek_size >= 1) ? s->short_seek_size : (64 * 1024);
}

int ff_winhttp_do_new_request2(URLContext *h, const char *uri, AVDictionary **opts)
{
    WinHTTPContext *s = h->priv_data;
    char hostname1[1024], hostname2[1024], proto1[16], proto2[16];
    int port1 = -1, port2 = -1;

    if (!s->location || !uri)
        return AVERROR(EINVAL);

    av_url_split(proto1, sizeof(proto1), NULL, 0, hostname1, sizeof(hostname1), &port1,
                 NULL, 0, s->location);
    av_url_split(proto2, sizeof(proto2), NULL, 0, hostname2, sizeof(hostname2), &port2,
                 NULL, 0, uri);
    if (port1 <= 0)
        port1 = av_strcasecmp(proto1, "http") == 0 ? 80 : 443;
    if (port2 <= 0)
        port2 = av_strcasecmp(proto2, "http") == 0 ? 80 : 443;
    if (port1 != port2 || av_strcasecmp(hostname1, hostname2) != 0)
        return AVERROR(EINVAL);

    s->off = 0;
    s->end_off = 0;
    s->eof = 0;

    if (opts && *opts) {
        int ret = av_opt_set_dict(s, opts);
        if (ret < 0)
            return ret;
    }

    av_freep(&s->location);
    s->location = av_strdup(uri);
    av_freep(&s->uri);
    s->uri = av_strdup(uri);
    if (!s->location || !s->uri)
        return AVERROR(ENOMEM);

    return winhttp_send_request(h, uri, s->off, s->end_off);
}

const URLProtocol ff_https_protocol = {
    .name                = "https",
    .url_open2           = winhttp_open,
    .url_read            = winhttp_read,
    .url_seek            = winhttp_seek,
    .url_close           = winhttp_close,
    .url_get_short_seek  = winhttp_get_short_seek,
    .priv_data_size      = sizeof(WinHTTPContext),
    .priv_data_class     = &winhttp_https_class,
    .flags               = URL_PROTOCOL_FLAG_NETWORK,
    .default_whitelist   = "http,https,tls,rtp,tcp,udp,crypto,httpproxy",
};
