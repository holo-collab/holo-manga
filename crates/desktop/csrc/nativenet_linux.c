// Linux native network stack (libsoup-3.0 loaded via dlopen) for desktop WASM extensions.
// WebKitGTK (holo-browser on Linux) uses libsoup-3.0 + GnuTLS + nghttp2 underneath, so
// using libsoup-3.0 gives the exact same TLS + HTTP/2 stack without adding a hard build
// or runtime dependency when libsoup-3.0 is absent.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <pthread.h>
#include <time.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/types.h>

typedef struct {
    int status;
    char *headers; // "name\nvalue\n" pairs
    uint8_t *body;
    size_t body_len;
    void *handle;
    char *error;
} hdn_result;

typedef struct {
    uint32_t domain;
    int code;
    char *message;
} hdn_gerror;

typedef void (*hdn_hdr_cb)(const char *name, const char *value, void *user_data);

typedef struct {
    int loaded;
    void *(*soup_session_new)(void);
    void (*soup_session_set_timeout)(void *, unsigned int);
    void (*soup_session_remove_feature_by_type)(void *, size_t);
    void (*soup_session_set_proxy_resolver)(void *, void *);
    void (*soup_session_abort)(void *);
    void *(*soup_session_send)(void *, void *, void *, hdn_gerror **);
    size_t (*soup_content_decoder_get_type)(void);
    void *(*soup_message_new)(const char *, const char *);
    void (*soup_message_set_flags)(void *, unsigned int);
    void *(*soup_message_get_request_headers)(void *);
    void *(*soup_message_get_response_headers)(void *);
    unsigned int (*soup_message_get_status)(void *);
    void (*soup_message_headers_replace)(void *, const char *, const char *);
    void (*soup_message_headers_append)(void *, const char *, const char *);
    void (*soup_message_headers_foreach)(void *, hdn_hdr_cb, void *);
    void (*soup_message_set_request_body_from_bytes)(void *, const char *, void *);
    void *(*g_bytes_new)(const void *, size_t);
    void (*g_bytes_unref)(void *);
    void (*g_object_unref)(void *);
    void (*g_error_free)(hdn_gerror *);
    ssize_t (*g_input_stream_read)(void *, void *, size_t, void *, hdn_gerror **);
    int (*g_input_stream_close)(void *, void *, hdn_gerror **);
    void *(*g_simple_proxy_resolver_new)(const char *, char **);
} hdn_soup_api;

static hdn_soup_api g_api;
static pthread_once_t g_once = PTHREAD_ONCE_INIT;
static pthread_key_t g_tls_key;
static int g_tls_key_ready = 0;

typedef struct {
    void *direct_sess;
    int direct_timeout;
    void *proxy_sess;
    int proxy_port;
    int proxy_timeout;
} hdn_tls_sessions;

static void destroy_tls_sessions(void *ptr) {
    hdn_tls_sessions *s = (hdn_tls_sessions *)ptr;
    if (!s) return;
    if (s->direct_sess) {
        g_api.soup_session_abort(s->direct_sess);
        g_api.g_object_unref(s->direct_sess);
    }
    if (s->proxy_sess) {
        g_api.soup_session_abort(s->proxy_sess);
        g_api.g_object_unref(s->proxy_sess);
    }
    free(s);
}

static void *create_soup_session(int timeout_s, int proxy_port) {
    void *sess = g_api.soup_session_new();
    if (!sess) return NULL;
    g_api.soup_session_set_timeout(sess, timeout_s > 0 ? (unsigned int)timeout_s : 30u);
    if (proxy_port > 0) {
        char proxy_uri[64];
        snprintf(proxy_uri, sizeof(proxy_uri), "http://127.0.0.1:%d", proxy_port);
        void *resolver = g_api.g_simple_proxy_resolver_new(proxy_uri, NULL);
        if (resolver) {
            g_api.soup_session_set_proxy_resolver(sess, resolver);
            g_api.g_object_unref(resolver);
        }
    }
    return sess;
}

static void *get_thread_soup_session(int timeout_s, int proxy_port, int *owned_out) {
    int eff_timeout = timeout_s > 0 ? timeout_s : 30;
    *owned_out = 0;
    if (!g_tls_key_ready) {
        *owned_out = 1;
        return create_soup_session(eff_timeout, proxy_port);
    }
    hdn_tls_sessions *s = (hdn_tls_sessions *)pthread_getspecific(g_tls_key);
    if (!s) {
        s = (hdn_tls_sessions *)calloc(1, sizeof(*s));
        if (!s) {
            *owned_out = 1;
            return create_soup_session(eff_timeout, proxy_port);
        }
        pthread_setspecific(g_tls_key, s);
    }
    if (proxy_port <= 0) {
        if (!s->direct_sess) {
            s->direct_sess = create_soup_session(eff_timeout, 0);
            s->direct_timeout = eff_timeout;
        } else if (s->direct_timeout != eff_timeout) {
            g_api.soup_session_set_timeout(s->direct_sess, (unsigned int)eff_timeout);
            s->direct_timeout = eff_timeout;
        }
        return s->direct_sess;
    }
    if (!s->proxy_sess || s->proxy_port != proxy_port) {
        if (s->proxy_sess) {
            g_api.soup_session_abort(s->proxy_sess);
            g_api.g_object_unref(s->proxy_sess);
        }
        s->proxy_sess = create_soup_session(eff_timeout, proxy_port);
        s->proxy_port = proxy_port;
        s->proxy_timeout = eff_timeout;
    } else if (s->proxy_timeout != eff_timeout) {
        g_api.soup_session_set_timeout(s->proxy_sess, (unsigned int)eff_timeout);
        s->proxy_timeout = eff_timeout;
    }
    return s->proxy_sess;
}

static void load_soup(void) {
    void *soup = dlopen("libsoup-3.0.so.0", RTLD_NOW | RTLD_LOCAL);
    if (!soup) return;
    void *glib = dlopen("libglib-2.0.so.0", RTLD_NOW | RTLD_LOCAL);
    void *gobj = dlopen("libgobject-2.0.so.0", RTLD_NOW | RTLD_LOCAL);
    void *gio = dlopen("libgio-2.0.so.0", RTLD_NOW | RTLD_LOCAL);
    if (!glib || !gobj || !gio) return;

#define SYM(lib, field) do { *(void **)(&g_api.field) = dlsym(lib, #field); if (!g_api.field) return; } while (0)
    SYM(soup, soup_session_new);
    SYM(soup, soup_session_set_timeout);
    SYM(soup, soup_session_remove_feature_by_type);
    SYM(soup, soup_session_set_proxy_resolver);
    SYM(soup, soup_session_abort);
    SYM(soup, soup_session_send);
    SYM(soup, soup_content_decoder_get_type);
    SYM(soup, soup_message_new);
    SYM(soup, soup_message_set_flags);
    SYM(soup, soup_message_get_request_headers);
    SYM(soup, soup_message_get_response_headers);
    SYM(soup, soup_message_get_status);
    SYM(soup, soup_message_headers_replace);
    SYM(soup, soup_message_headers_append);
    SYM(soup, soup_message_headers_foreach);
    SYM(soup, soup_message_set_request_body_from_bytes);
    SYM(glib, g_bytes_new);
    SYM(glib, g_bytes_unref);
    SYM(glib, g_error_free);
    SYM(gobj, g_object_unref);
    SYM(gio, g_input_stream_read);
    SYM(gio, g_input_stream_close);
    SYM(gio, g_simple_proxy_resolver_new);
#undef SYM
    if (pthread_key_create(&g_tls_key, destroy_tls_sessions) == 0) {
        g_tls_key_ready = 1;
    }
    g_api.loaded = 1;
}

static char *dup_cstr(const char *s) {
    if (!s) s = "";
    size_t n = strlen(s);
    char *p = (char *)malloc(n + 1);
    if (p) memcpy(p, s, n + 1);
    return p;
}

typedef struct {
    char *buf;
    size_t len;
    size_t cap;
    int oom;
} hdn_buf;

static void buf_append_sanitized(hdn_buf *b, const char *s) {
    if (b->oom || !s) return;
    size_t n = strlen(s);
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

static void collect_header(const char *name, const char *value, void *ud) {
    hdn_buf *b = (hdn_buf *)ud;
    buf_append_sanitized(b, name);
    buf_append_sanitized(b, value);
}

int hdn_available(void) {
    pthread_once(&g_once, load_soup);
    return g_api.loaded;
}

void hdn_send(const char *method, const char *url, const char *hdrs, const uint8_t *body, size_t blen, int timeout_s, size_t max_body, int proxy_port, hdn_result *out) {
    memset(out, 0, sizeof(*out));
    if (!hdn_available()) {
        out->error = dup_cstr("libsoup-3.0 is not available");
        return;
    }
    void *msg = g_api.soup_message_new(method, url);
    if (!msg) {
        out->error = dup_cstr("bad address");
        return;
    }
    // SOUP_MESSAGE_NO_REDIRECT = 1 << 1
    g_api.soup_message_set_flags(msg, 2u);

    void *req_hdrs = g_api.soup_message_get_request_headers(msg);
    char *content_type = NULL;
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
                char *k = (char *)malloc(klen + 1);
                char *v = (char *)malloc(vlen + 1);
                if (k && v) {
                    memcpy(k, p, klen);
                    k[klen] = '\0';
                    memcpy(v, val, vlen);
                    v[vlen] = '\0';
                    if (strcasecmp(k, "content-type") == 0) {
                        free(content_type);
                        content_type = dup_cstr(v);
                    } else if (strcasecmp(k, "user-agent") == 0 || strcasecmp(k, "cookie") == 0 || strcasecmp(k, "accept-encoding") == 0) {
                        g_api.soup_message_headers_replace(req_hdrs, k, v);
                    } else {
                        g_api.soup_message_headers_append(req_hdrs, k, v);
                    }
                }
                free(k);
                free(v);
            }
            p = nl2 + 1;
        }
    }

    if (blen > 0) {
        void *gbytes = g_api.g_bytes_new(body, blen);
        g_api.soup_message_set_request_body_from_bytes(msg, content_type ? content_type : "application/octet-stream", gbytes);
        g_api.g_bytes_unref(gbytes);
    }
    free(content_type);

    int owned_sess = 0;
    void *sess = get_thread_soup_session(timeout_s, proxy_port, &owned_sess);
    if (!sess) {
        out->error = dup_cstr("failed to create HTTP session");
        g_api.g_object_unref(msg);
        return;
    }

    hdn_gerror *err = NULL;
    void *stream = g_api.soup_session_send(sess, msg, NULL, &err);
    if (!stream) {
        out->error = dup_cstr(err && err->message ? err->message : "request failed");
        if (err) g_api.g_error_free(err);
        if (owned_sess) {
            g_api.soup_session_abort(sess);
            g_api.g_object_unref(sess);
        }
        g_api.g_object_unref(msg);
        return;
    }

    out->status = (int)g_api.soup_message_get_status(msg);
    hdn_buf hbuf = {0};
    void *resp_hdrs = g_api.soup_message_get_response_headers(msg);
    g_api.soup_message_headers_foreach(resp_hdrs, collect_header, &hbuf);
    if (hbuf.oom) {
        free(hbuf.buf);
        out->error = dup_cstr("out of memory");
        g_api.g_input_stream_close(stream, NULL, NULL);
        g_api.g_object_unref(stream);
        if (owned_sess) {
            g_api.soup_session_abort(sess);
            g_api.g_object_unref(sess);
        }
        g_api.g_object_unref(msg);
        return;
    }
    out->headers = hbuf.buf ? hbuf.buf : dup_cstr("");

    if (strcasecmp(method, "HEAD") != 0) {
        uint8_t *data = NULL;
        size_t len = 0;
        size_t cap = 0;
        uint8_t chunk[16384];
        struct timespec read_start;
        clock_gettime(CLOCK_MONOTONIC, &read_start);
        long max_read_s = (timeout_s > 0 ? timeout_s : 30) + 15;
        for (;;) {
            struct timespec now;
            clock_gettime(CLOCK_MONOTONIC, &now);
            if ((now.tv_sec - read_start.tv_sec) >= max_read_s) {
                free(data);
                out->error = dup_cstr("timed out");
                g_api.g_input_stream_close(stream, NULL, NULL);
                g_api.g_object_unref(stream);
                if (owned_sess) {
                    g_api.soup_session_abort(sess);
                    g_api.g_object_unref(sess);
                }
                g_api.g_object_unref(msg);
                return;
            }
            hdn_gerror *rerr = NULL;
            ssize_t n = g_api.g_input_stream_read(stream, chunk, sizeof(chunk), NULL, &rerr);
            if (n < 0) {
                free(data);
                out->error = dup_cstr(rerr && rerr->message ? rerr->message : "body read failed");
                if (rerr) g_api.g_error_free(rerr);
                g_api.g_input_stream_close(stream, NULL, NULL);
                g_api.g_object_unref(stream);
                if (owned_sess) {
                    g_api.soup_session_abort(sess);
                    g_api.g_object_unref(sess);
                }
                g_api.g_object_unref(msg);
                return;
            }
            if (n == 0) break;
            if (len + (size_t)n > max_body) {
                free(data);
                out->error = dup_cstr("the answer is too large");
                g_api.g_input_stream_close(stream, NULL, NULL);
                g_api.g_object_unref(stream);
                if (owned_sess) {
                    g_api.soup_session_abort(sess);
                    g_api.g_object_unref(sess);
                }
                g_api.g_object_unref(msg);
                return;
            }
            if (len + (size_t)n > cap) {
                size_t ncap = cap ? cap * 2 : 16384;
                while (ncap < len + (size_t)n) ncap *= 2;
                uint8_t *nd = (uint8_t *)realloc(data, ncap);
                if (!nd) {
                    free(data);
                    out->error = dup_cstr("out of memory");
                    g_api.g_input_stream_close(stream, NULL, NULL);
                    g_api.g_object_unref(stream);
                    if (owned_sess) {
                        g_api.soup_session_abort(sess);
                        g_api.g_object_unref(sess);
                    }
                    g_api.g_object_unref(msg);
                    return;
                }
                data = nd;
                cap = ncap;
            }
            memcpy(data + len, chunk, (size_t)n);
            len += (size_t)n;
        }
        out->body = data;
        out->body_len = len;
        out->handle = data;
    }

    g_api.g_input_stream_close(stream, NULL, NULL);
    g_api.g_object_unref(stream);
    if (owned_sess) {
        g_api.soup_session_abort(sess);
        g_api.g_object_unref(sess);
    }
    g_api.g_object_unref(msg);
}

void hdn_free(hdn_result *r) {
    free(r->headers);
    free(r->handle);
    free(r->error);
}
