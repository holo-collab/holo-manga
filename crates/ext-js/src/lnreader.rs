//! Runtime adapter that wraps LNReader v3.0.0 CommonJS JS plugins into self-contained
//! Holo Manga `holoMain()` JavaScript modules backed by native Rust `holoHost` bindings
//! (`http`, `htmlParse`/`htmlIds`/`htmlInt`/`htmlStr`, `prefGet`/`prefSet`).

/// Wraps an LNReader v3.0.0 CommonJS plugin bundle into a runnable Holo JS extension module.
pub fn wrap_plugin_js(raw_js: &str, id: &str, name: &str, lang: &str, site: &str, source_id: i64) -> String {
    let meta = serde_json::json!({
        "id": id,
        "name": name,
        "lang": lang,
        "site": site,
        "sourceId": source_id,
    });
    format!("{LNREADER_SHIM_HEAD}\nvar __HOLO_LN_META = {meta};\n(function(module, exports, require) {{\n{raw_js}\n}})(__holoLnModule, __holoLnModule.exports, __holoLnRequire);\n{LNREADER_SHIM_TAIL}")
}

/// Re-wraps an already-installed LNReader `.js` module with the current `LNREADER_SHIM_HEAD` and
/// `LNREADER_SHIM_TAIL` if it was installed by an older app build. Returns `None` when the module
/// already matches the current shim (preserving the zero-copy mmap fast path) or is not an
/// LNReader wrapper.
pub fn refresh_wrapped_js(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.starts_with(LNREADER_SHIM_HEAD.as_bytes()) && bytes.ends_with(LNREADER_SHIM_TAIL.as_bytes()) {
        return None;
    }
    const META_MARKER: &str = "\nvar __HOLO_LN_META = ";
    const WRAP_START: &str = ";\n(function(module, exports, require) {\n";
    const WRAP_END: &str = "\n})(__holoLnModule, __holoLnModule.exports, __holoLnRequire);";
    let text = std::str::from_utf8(bytes).ok()?;
    let meta_pos = text.find(META_MARKER)?;
    let wrap_start_pos = text[meta_pos..].find(WRAP_START)? + meta_pos;
    let body_start = wrap_start_pos + WRAP_START.len();
    let wrap_end_pos = text.rfind(WRAP_END)?;
    if wrap_end_pos < body_start {
        return None;
    }
    let meta_line = &text[meta_pos + 1..wrap_start_pos]; // "var __HOLO_LN_META = {...}"
    let raw_js = &text[body_start..wrap_end_pos];
    let rebuilt = format!(
        "{LNREADER_SHIM_HEAD}\n{meta_line}{WRAP_START}{raw_js}{WRAP_END}\n{LNREADER_SHIM_TAIL}"
    );
    Some(rebuilt.into_bytes())
}

const LNREADER_SHIM_HEAD: &str = r#"
(function() {
var __holoLnModule = { exports: {} };

// --- Standard Web / Node globals expected by LNReader v3.0.0 plugins ---
if (typeof globalThis.window === 'undefined') globalThis.window = globalThis;
if (typeof globalThis.self === 'undefined') globalThis.self = globalThis;

if (typeof globalThis.console === 'undefined') {
    globalThis.console = {
        log: function() {},
        info: function() {},
        warn: function() {},
        error: function() {},
        debug: function() {}
    };
}

// Always install a microtask-backed setTimeout/clearTimeout (replacing HOLO_COMPAT_SHIM's no-op stub
// so `await new Promise(r => setTimeout(r, ms))` resolves instead of leaving Promises hanging).
// Deferring positive delays by 2 microtasks ensures synchronous `fetchApi()` completions and
// `finally { clearTimeout(t); }` cleanups always settle before AbortController / race timers fire.
var __timerSeq = 1;
var __timerActive = {};
globalThis.setTimeout = function(fn, delay) {
    var id = __timerSeq++;
    var args = Array.prototype.slice.call(arguments, 2);
    __timerActive[id] = true;
    if (typeof fn === 'function') {
        var ms = Number(delay) || 0;
        var hops = ms >= 1000 ? 12 : (ms > 0 ? 4 : 1);
        function step(rem) {
            if (!__timerActive[id]) return;
            if (rem > 0) {
                Promise.resolve().then(function() { step(rem - 1); });
                return;
            }
            delete __timerActive[id];
            try { fn.apply(undefined, args); } catch (_) {}
        }
        step(hops);
    }
    return id;
};
globalThis.clearTimeout = function(id) {
    delete __timerActive[id];
};

if (typeof globalThis.AbortController === 'undefined') {
    globalThis.AbortController = function AbortController() {
        this.signal = {
            aborted: false,
            reason: undefined,
            addEventListener: function() {},
            removeEventListener: function() {}
        };
    };
    globalThis.AbortController.prototype.abort = function(reason) {
        this.signal.aborted = true;
        this.signal.reason = reason;
    };
}

// --- Base64 (atob / btoa) ---
var __B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
if (typeof globalThis.btoa === 'undefined') {
    globalThis.btoa = function(str) {
        var s = String(str);
        var out = '';
        for (var i = 0; i < s.length; i += 3) {
            var a = s.charCodeAt(i) & 0xff;
            var b = i + 1 < s.length ? s.charCodeAt(i + 1) & 0xff : 0;
            var c = i + 2 < s.length ? s.charCodeAt(i + 2) & 0xff : 0;
            var n = (a << 16) | (b << 8) | c;
            out += __B64[(n >> 18) & 63] + __B64[(n >> 12) & 63] +
                (i + 1 < s.length ? __B64[(n >> 6) & 63] : '=') +
                (i + 2 < s.length ? __B64[n & 63] : '=');
        }
        return out;
    };
}
if (typeof globalThis.atob === 'undefined') {
    globalThis.atob = function(str) {
        var s = String(str).replace(/[\t\n\f\r =]+/g, '');
        var out = '';
        var buf = 0, bits = 0;
        for (var i = 0; i < s.length; i++) {
            var idx = __B64.indexOf(s[i]);
            if (idx < 0) continue;
            buf = (buf << 6) | idx;
            bits += 6;
            if (bits >= 8) {
                bits -= 8;
                out += String.fromCharCode((buf >> bits) & 0xff);
            }
        }
        return out;
    };
}

// --- UTF-8 helpers + TextEncoder / TextDecoder + Buffer ---
function __utf8Encode(str) {
    var s = String(str || '');
    var out = [];
    for (var i = 0; i < s.length; i++) {
        var c = s.charCodeAt(i);
        if (c < 0x80) {
            out.push(c);
        } else if (c < 0x800) {
            out.push(0xc0 | (c >> 6), 0x80 | (c & 0x3f));
        } else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
            var lo = s.charCodeAt(++i);
            var cp = 0x10000 + (((c & 0x3ff) << 10) | (lo & 0x3ff));
            out.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 0x3f), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
        } else {
            out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 0x3f), 0x80 | (c & 0x3f));
        }
    }
    return new Uint8Array(out);
}

function __utf8Decode(bytes) {
    if (!bytes) return '';
    var arr = (bytes instanceof Uint8Array) ? bytes : new Uint8Array(bytes.buffer || bytes);
    var len = arr.length;
    if (len === 0) return '';
    var chunks = [];
    var codes = [];
    for (var i = 0; i < len;) {
        var b0 = arr[i++];
        if (b0 < 0x80) {
            codes.push(b0);
        } else if ((b0 & 0xe0) === 0xc0 && i < len) {
            codes.push(((b0 & 0x1f) << 6) | (arr[i++] & 0x3f));
        } else if ((b0 & 0xf0) === 0xe0 && i + 1 < len) {
            codes.push(((b0 & 0x0f) << 12) | ((arr[i++] & 0x3f) << 6) | (arr[i++] & 0x3f));
        } else if ((b0 & 0xf8) === 0xf0 && i + 2 < len) {
            var cp = ((b0 & 0x07) << 18) | ((arr[i++] & 0x3f) << 12) | ((arr[i++] & 0x3f) << 6) | (arr[i++] & 0x3f);
            cp -= 0x10000;
            codes.push(0xd800 | (cp >> 10), 0xdc00 | (cp & 0x3ff));
        } else {
            codes.push(0xfffd);
        }
        if (codes.length >= 4096) {
            chunks.push(String.fromCharCode.apply(null, codes));
            codes.length = 0;
        }
    }
    if (codes.length > 0) chunks.push(String.fromCharCode.apply(null, codes));
    return chunks.length === 1 ? chunks[0] : chunks.join('');
}

if (typeof globalThis.TextEncoder === 'undefined') {
    globalThis.TextEncoder = function TextEncoder() { this.encoding = 'utf-8'; };
    globalThis.TextEncoder.prototype.encode = function(s) { return __utf8Encode(s); };
}
if (typeof globalThis.TextDecoder === 'undefined') {
    globalThis.TextDecoder = function TextDecoder(enc) { this.encoding = String(enc || 'utf-8').toLowerCase(); };
    globalThis.TextDecoder.prototype.decode = function(buf) { return __utf8Decode(buf); };
}

if (typeof globalThis.Buffer === 'undefined') {
    function __Buf(u8) {
        this._u8 = u8;
        this.length = u8.length;
        for (var i = 0; i < u8.length; i++) this[i] = u8[i];
    }
    __Buf.from = function(input, enc) {
        if (input instanceof __Buf) return new __Buf(new Uint8Array(input._u8));
        if (input instanceof Uint8Array) return new __Buf(input);
        if (Array.isArray(input)) return new __Buf(new Uint8Array(input));
        var s = String(input || '');
        var e = String(enc || 'utf8').toLowerCase();
        if (e === 'base64') {
            var bin = globalThis.atob(s);
            var u = new Uint8Array(bin.length);
            for (var i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i);
            return new __Buf(u);
        }
        if (e === 'hex') {
            var clean = s.replace(/[^0-9a-fA-F]/g, '');
            var u2 = new Uint8Array(clean.length >> 1);
            for (var j = 0; j < u2.length; j++) u2[j] = parseInt(clean.slice(j * 2, j * 2 + 2), 16);
            return new __Buf(u2);
        }
        return new __Buf(__utf8Encode(s));
    };
    __Buf.isBuffer = function(x) { return x instanceof __Buf; };
    __Buf.prototype.toString = function(enc) {
        var e = String(enc || 'utf8').toLowerCase();
        if (e === 'base64') {
            var bin = '';
            for (var i = 0; i < this._u8.length; i++) bin += String.fromCharCode(this._u8[i]);
            return globalThis.btoa(bin);
        }
        if (e === 'hex') {
            var h = '';
            for (var j = 0; j < this._u8.length; j++) h += (this._u8[j] < 16 ? '0' : '') + this._u8[j].toString(16);
            return h;
        }
        return __utf8Decode(this._u8);
    };
    globalThis.Buffer = __Buf;
}

// --- URLSearchParams ---
if (typeof globalThis.URLSearchParams === 'undefined') {
    function __URLSearchParams(init) {
        this._list = [];
        if (!init) return;
        if (typeof init === 'string') {
            var s = init.charAt(0) === '?' ? init.slice(1) : init;
            if (!s) return;
            var parts = s.split('&');
            for (var i = 0; i < parts.length; i++) {
                if (!parts[i]) continue;
                var eq = parts[i].indexOf('=');
                var k = eq >= 0 ? parts[i].slice(0, eq) : parts[i];
                var v = eq >= 0 ? parts[i].slice(eq + 1) : '';
                try { k = decodeURIComponent(k.replace(/\+/g, ' ')); } catch (_) {}
                try { v = decodeURIComponent(v.replace(/\+/g, ' ')); } catch (_) {}
                this._list.push([k, v]);
            }
        } else if (init instanceof __URLSearchParams) {
            for (var a = 0; a < init._list.length; a++) this._list.push([init._list[a][0], init._list[a][1]]);
        } else if (Array.isArray(init)) {
            for (var b = 0; b < init.length; b++) {
                if (init[b] && init[b].length >= 2) this._list.push([String(init[b][0]), String(init[b][1])]);
            }
        } else if (typeof init === 'object') {
            var ks = Object.keys(init);
            for (var c = 0; c < ks.length; c++) {
                if (init[ks[c]] !== undefined) this._list.push([String(ks[c]), String(init[ks[c]])]);
            }
        }
    }
    __URLSearchParams.prototype.append = function(k, v) { this._list.push([String(k), String(v)]); };
    __URLSearchParams.prototype.delete = function(k) {
        var key = String(k);
        this._list = this._list.filter(function(p) { return p[0] !== key; });
    };
    __URLSearchParams.prototype.get = function(k) {
        var key = String(k);
        for (var i = 0; i < this._list.length; i++) if (this._list[i][0] === key) return this._list[i][1];
        return null;
    };
    __URLSearchParams.prototype.getAll = function(k) {
        var key = String(k), out = [];
        for (var i = 0; i < this._list.length; i++) if (this._list[i][0] === key) out.push(this._list[i][1]);
        return out;
    };
    __URLSearchParams.prototype.has = function(k) { return this.get(k) !== null; };
    __URLSearchParams.prototype.set = function(k, v) {
        var key = String(k), val = String(v), replaced = false, next = [];
        for (var i = 0; i < this._list.length; i++) {
            if (this._list[i][0] === key) {
                if (!replaced) { next.push([key, val]); replaced = true; }
            } else {
                next.push(this._list[i]);
            }
        }
        if (!replaced) next.push([key, val]);
        this._list = next;
    };
    __URLSearchParams.prototype.sort = function() {
        this._list.sort(function(a, b) { return a[0] < b[0] ? -1 : (a[0] > b[0] ? 1 : 0); });
    };
    __URLSearchParams.prototype.forEach = function(cb, thisArg) {
        for (var i = 0; i < this._list.length; i++) cb.call(thisArg, this._list[i][1], this._list[i][0], this);
    };
    __URLSearchParams.prototype.entries = function() { return this._list.slice()[Symbol.iterator](); };
    __URLSearchParams.prototype.keys = function() { return this._list.map(function(p) { return p[0]; })[Symbol.iterator](); };
    __URLSearchParams.prototype.values = function() { return this._list.map(function(p) { return p[1]; })[Symbol.iterator](); };
    if (typeof Symbol !== 'undefined' && Symbol.iterator) {
        __URLSearchParams.prototype[Symbol.iterator] = __URLSearchParams.prototype.entries;
    }
    __URLSearchParams.prototype.toString = function() {
        return this._list.map(function(p) {
            return encodeURIComponent(p[0]).replace(/%20/g, '+') + '=' + encodeURIComponent(p[1]).replace(/%20/g, '+');
        }).join('&');
    };
    globalThis.URLSearchParams = __URLSearchParams;
}

// --- URL ---
if (typeof globalThis.URL === 'undefined') {
    function __URL(input, base) {
        var full = base ? __absUrl(String(base), String(input)) : String(input);
        var m = full.match(/^([a-zA-Z][a-zA-Z0-9+.\-]*:)\/\/([^\/?#]*)([^?#]*)(\?[^#]*)?(#.*)?$/);
        if (!m) throw new TypeError('Invalid URL: ' + full);
        this.protocol = m[1].toLowerCase();
        var auth = m[2] || '';
        var at = auth.lastIndexOf('@');
        var hostPort = at >= 0 ? auth.slice(at + 1) : auth;
        this.host = hostPort;
        var colon = hostPort.lastIndexOf(':');
        if (colon >= 0 && hostPort.indexOf(']') < colon) {
            this.hostname = hostPort.slice(0, colon).toLowerCase();
            this.port = hostPort.slice(colon + 1);
        } else {
            this.hostname = hostPort.toLowerCase();
            this.port = '';
        }
        this.origin = this.protocol + '//' + this.host;
        this.pathname = m[3] || '/';
        this._searchParams = new globalThis.URLSearchParams(m[4] || '');
        this.hash = m[5] || '';
    }
    Object.defineProperty(__URL.prototype, 'search', {
        get: function() { var s = this._searchParams.toString(); return s ? '?' + s : ''; },
        set: function(v) { this._searchParams = new globalThis.URLSearchParams(String(v || '')); }
    });
    Object.defineProperty(__URL.prototype, 'searchParams', {
        get: function() { return this._searchParams; }
    });
    Object.defineProperty(__URL.prototype, 'href', {
        get: function() { return this.origin + this.pathname + this.search + this.hash; },
        set: function(v) {
            var u = new __URL(v);
            this.protocol = u.protocol; this.host = u.host; this.hostname = u.hostname;
            this.port = u.port; this.origin = u.origin; this.pathname = u.pathname;
            this._searchParams = u._searchParams; this.hash = u.hash;
        }
    });
    __URL.prototype.toString = function() { return this.href; };
    __URL.prototype.toJSON = function() { return this.href; };
    globalThis.URL = __URL;
}

// --- Headers ---
if (typeof globalThis.Headers === 'undefined') {
    function __Headers(init) {
        this._map = {};
        if (!init) return;
        if (init instanceof __Headers) {
            var ks = Object.keys(init._map);
            for (var i = 0; i < ks.length; i++) this._map[ks[i]] = init._map[ks[i]];
        } else if (Array.isArray(init)) {
            for (var a = 0; a < init.length; a++) {
                if (init[a] && init[a].length >= 2) this.append(init[a][0], init[a][1]);
            }
        } else if (typeof init === 'object') {
            var keys = Object.keys(init);
            for (var b = 0; b < keys.length; b++) {
                if (init[keys[b]] !== undefined && init[keys[b]] !== null) this.set(keys[b], init[keys[b]]);
            }
        }
    }
    __Headers.prototype.get = function(k) { var v = this._map[String(k).toLowerCase()]; return v === undefined ? null : v; };
    __Headers.prototype.has = function(k) { return Object.prototype.hasOwnProperty.call(this._map, String(k).toLowerCase()); };
    __Headers.prototype.set = function(k, v) { this._map[String(k).toLowerCase()] = String(v); };
    __Headers.prototype.append = function(k, v) {
        var lk = String(k).toLowerCase();
        this._map[lk] = this._map[lk] ? (this._map[lk] + ', ' + String(v)) : String(v);
    };
    __Headers.prototype.delete = function(k) { delete this._map[String(k).toLowerCase()]; };
    __Headers.prototype.forEach = function(cb, thisArg) {
        var ks = Object.keys(this._map);
        for (var i = 0; i < ks.length; i++) cb.call(thisArg, this._map[ks[i]], ks[i], this);
    };
    __Headers.prototype.entries = function() {
        var m = this._map;
        return Object.keys(m).map(function(k) { return [k, m[k]]; });
    };
    __Headers.prototype.keys = function() { return Object.keys(this._map); };
    __Headers.prototype.values = function() { var m = this._map; return Object.keys(m).map(function(k) { return m[k]; }); };
    globalThis.Headers = __Headers;
}

// --- FormData ---
if (typeof globalThis.FormData === 'undefined') {
    function __FormData() { this._entries = []; }
    __FormData.prototype.append = function(k, v) { this._entries.push([String(k), String(v === undefined || v === null ? '' : v)]); };
    __FormData.prototype.set = function(k, v) {
        var key = String(k), val = String(v === undefined || v === null ? '' : v), done = false, next = [];
        for (var i = 0; i < this._entries.length; i++) {
            if (this._entries[i][0] === key) { if (!done) { next.push([key, val]); done = true; } }
            else next.push(this._entries[i]);
        }
        if (!done) next.push([key, val]);
        this._entries = next;
    };
    __FormData.prototype.get = function(k) {
        var key = String(k);
        for (var i = 0; i < this._entries.length; i++) if (this._entries[i][0] === key) return this._entries[i][1];
        return null;
    };
    __FormData.prototype.getAll = function(k) {
        var key = String(k), out = [];
        for (var i = 0; i < this._entries.length; i++) if (this._entries[i][0] === key) out.push(this._entries[i][1]);
        return out;
    };
    __FormData.prototype.has = function(k) { return this.get(k) !== null; };
    __FormData.prototype.delete = function(k) {
        var key = String(k);
        this._entries = this._entries.filter(function(e) { return e[0] !== key; });
    };
    __FormData.prototype.forEach = function(cb, thisArg) {
        for (var i = 0; i < this._entries.length; i++) cb.call(thisArg, this._entries[i][1], this._entries[i][0], this);
    };
    __FormData.prototype.entries = function() { return this._entries.slice(); };
    globalThis.FormData = __FormData;
}

// --- HTML entity decoder for htmlparser2 fallback ---
function __decodeEntities(s) {
    if (!s || s.indexOf('&') === -1) return s || '';
    return String(s).replace(/&(#x[0-9a-fA-F]+|#[0-9]+|[a-zA-Z]+);/g, function(m, e) {
        if (e[0] === '#') {
            var code = (e[1] === 'x' || e[1] === 'X') ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10);
            return (isFinite(code) && code > 0) ? String.fromCodePoint(code) : m;
        }
        switch (e) {
            case 'amp': return '&';
            case 'lt': return '<';
            case 'gt': return '>';
            case 'quot': return '"';
            case 'apos': return "'";
            case 'nbsp': return ' ';
            case 'mdash': return '\u2014';
            case 'ndash': return '\u2013';
            case 'hellip': return '\u2026';
            case 'lsquo': return '\u2018';
            case 'rsquo': return '\u2019';
            case 'ldquo': return '\u201C';
            case 'rdquo': return '\u201D';
            default: return m;
        }
    });
}

// --- URL helpers ---
function __absUrl(base, rel) {
    if (!rel) return '';
    var u = String(rel).trim();
    if (!u) return '';
    if (/^https?:\/\//i.test(u) || /^data:/i.test(u)) return u;
    if (!base) return u;
    var b = String(base).trim();
    if (u.indexOf('//') === 0) {
        var scheme = /^http:\/\//i.test(b) ? 'http:' : 'https:';
        return scheme + u;
    }
    var m = b.match(/^(https?:\/\/[^\/?#]+)/i);
    if (!m) return u;
    var origin = m[1];
    if (u[0] === '/') return origin + u;
    var noQ = b.split('#')[0].split('?')[0];
    var slash = noQ.lastIndexOf('/');
    var dir = slash > 8 ? noQ.slice(0, slash + 1) : (origin + '/');
    return dir + u;
}

// --- Tab-escape helpers for Holo wire protocol ---
function __esc(s) {
    return String(s === undefined || s === null ? '' : s)
        .replace(/\\/g, '\\\\')
        .replace(/\t/g, '\\t')
        .replace(/\r/g, '')
        .replace(/\n/g, '\\n');
}

// --- holoHost.http wrapper for @libs/fetch ---
function __encodeHeaders(h) {
    var pairs = [];
    if (!h) return pairs;
    if (Array.isArray(h)) {
        for (var i = 0; i < h.length; i++) {
            if (h[i] && h[i].length >= 2) pairs.push([String(h[i][0]), String(h[i][1])]);
        }
    } else if (typeof h.forEach === 'function' && typeof h.get === 'function') {
        h.forEach(function(v, k) { pairs.push([String(k), String(v)]); });
    } else if (typeof h === 'object') {
        var keys = Object.keys(h);
        for (var j = 0; j < keys.length; j++) {
            var k = keys[j];
            if (h[k] !== undefined && h[k] !== null) pairs.push([String(k), String(h[k])]);
        }
    }
    return pairs;
}

function __urlOrigin(u) {
    var m = String(u || '').match(/^(https?:\/\/[^\/?#]+)/i);
    return m ? m[1].toLowerCase() : '';
}

function __parseHttpRespBytes(buf) {
    if (!buf || !buf.length) return { status: 0, statusText: 'No response', headers: {}, bodyBytes: new Uint8Array(0) };
    var pos = 0, len = buf.length;
    function line() {
        if (pos >= len) return null;
        var nl = pos;
        while (nl < len && buf[nl] !== 10) nl++;
        if (nl >= len) return null;
        var s = __utf8Decode(buf.subarray(pos, nl));
        pos = nl + 1;
        return s;
    }
    var statusStr = line();
    if (statusStr === null) return { status: 0, statusText: __utf8Decode(buf), headers: {}, bodyBytes: new Uint8Array(0) };
    var status = parseInt(statusStr, 10) || 0;
    var reason = line() || '';
    line(); // sent_ms
    line(); // received_ms
    var hCount = parseInt(line() || '0', 10) || 0;
    var headers = {};
    for (var i = 0; i < hCount; i++) {
        var k = line();
        var v = line();
        if (k === null || v === null) break;
        headers[k.trim().toLowerCase()] = v;
    }
    return { status: status, statusText: reason || String(status), headers: headers, bodyBytes: buf.subarray(pos) };
}

function __makeHeaders(map) {
    var lower = {};
    if (map) {
        var ks = Object.keys(map);
        for (var i = 0; i < ks.length; i++) lower[ks[i].toLowerCase()] = String(map[ks[i]]);
    }
    return {
        get: function(k) { var v = lower[String(k).toLowerCase()]; return v === undefined ? null : v; },
        has: function(k) { return Object.prototype.hasOwnProperty.call(lower, String(k).toLowerCase()); },
        forEach: function(cb) { Object.keys(lower).forEach(function(k) { cb(lower[k], k); }); },
        entries: function() { return Object.keys(lower).map(function(k) { return [k, lower[k]]; }); }
    };
}

var __lastHttpStatus = 0;
var __lastBodyBytes = null;

function __sendHttpOnce(method, reqUrl, headers, bodyVal) {
    var lines = [method, reqUrl, String(headers.length)];
    for (var i = 0; i < headers.length; i++) {
        lines.push(headers[i][0].replace(/[\r\n]/g, ''));
        lines.push(headers[i][1].replace(/[\r\n]/g, ''));
    }
    var rlen;
    if (bodyVal instanceof Uint8Array) {
        lines.push(String(bodyVal.byteLength));
        var headBytes = __utf8Encode(lines.join('\n') + '\n');
        var reqBytes = new Uint8Array(headBytes.byteLength + bodyVal.byteLength);
        reqBytes.set(headBytes, 0);
        reqBytes.set(bodyVal, headBytes.byteLength);
        rlen = holoHost.http(reqBytes, reqBytes.byteLength);
    } else {
        var bodyStr = String(bodyVal || '');
        var utf8Len = 0;
        for (var c = 0; c < bodyStr.length; c++) {
            var code = bodyStr.charCodeAt(c);
            if (code < 0x80) utf8Len += 1;
            else if (code < 0x800) utf8Len += 2;
            else if (code >= 0xD800 && code <= 0xDBFF) { utf8Len += 4; c++; }
            else utf8Len += 3;
        }
        lines.push(String(utf8Len));
        var req = lines.join('\n') + '\n' + bodyStr;
        rlen = holoHost.http(req);
    }
    if (rlen < 0) return null;
    var rawBuf = new Uint8Array(rlen);
    if (!holoHost.take(rawBuf, rlen)) return null;
    return __parseHttpRespBytes(rawBuf);
}

function __fetchApi(url, init) {
    try {
        var opts = init || {};
        var reqUrl = String(url || '').trim();
        if (reqUrl && !/^https?:\/\//i.test(reqUrl)) {
            var baseSite = (typeof __plugin !== 'undefined' && __plugin && __plugin.site) || (__HOLO_LN_META && __HOLO_LN_META.site) || '';
            if (baseSite) reqUrl = __absUrl(baseSite, reqUrl);
        }
        var method = String(opts.method || 'GET').toUpperCase();
        var headers = __encodeHeaders(opts.headers);
        if (opts.referrer && !headers.some(function(h) { return h[0].toLowerCase() === 'referer'; })) {
            headers.push(['Referer', String(opts.referrer)]);
        }
        var bodyVal = '';
        if (opts.body !== undefined && opts.body !== null) {
            if (opts.body instanceof Uint8Array) {
                bodyVal = opts.body;
            } else if (typeof ArrayBuffer !== 'undefined' && opts.body instanceof ArrayBuffer) {
                bodyVal = new Uint8Array(opts.body);
            } else if (typeof ArrayBuffer !== 'undefined' && ArrayBuffer.isView && ArrayBuffer.isView(opts.body)) {
                bodyVal = new Uint8Array(opts.body.buffer, opts.body.byteOffset, opts.body.byteLength);
            } else if (typeof globalThis.Buffer !== 'undefined' && globalThis.Buffer.isBuffer && globalThis.Buffer.isBuffer(opts.body) && opts.body._u8) {
                bodyVal = opts.body._u8;
            } else if (typeof globalThis.FormData !== 'undefined' && opts.body instanceof globalThis.FormData) {
                var boundary = '----HoloFormBoundary7MA4YWxkTrZu0gW';
                var parts = [];
                var ents = opts.body._entries || [];
                for (var fi = 0; fi < ents.length; fi++) {
                    parts.push('--' + boundary + '\r\nContent-Disposition: form-data; name="' +
                        ents[fi][0].replace(/"/g, '\\"') + '"\r\n\r\n' + ents[fi][1] + '\r\n');
                }
                parts.push('--' + boundary + '--\r\n');
                bodyVal = parts.join('');
                if (!headers.some(function(h) { return h[0].toLowerCase() === 'content-type'; })) {
                    headers.push(['Content-Type', 'multipart/form-data; boundary=' + boundary]);
                }
            } else if (typeof globalThis.URLSearchParams !== 'undefined' && opts.body instanceof globalThis.URLSearchParams) {
                bodyVal = opts.body.toString();
                if (!headers.some(function(h) { return h[0].toLowerCase() === 'content-type'; })) {
                    headers.push(['Content-Type', 'application/x-www-form-urlencoded; charset=UTF-8']);
                }
            } else {
                bodyVal = (typeof opts.body === 'string') ? opts.body : String(opts.body);
            }
        }
        var followRedirects = opts.redirect !== 'manual';
        var curUrl = reqUrl;
        var curMethod = method;
        var curHeaders = headers;
        var curBody = bodyVal;
        var parsed = null;
        var hops = 0;
        for (var attempt = 0; attempt <= 10; attempt++) {
            parsed = __sendHttpOnce(curMethod, curUrl, curHeaders, curBody);
            if (!parsed) return Promise.reject(new Error('HTTP request failed'));
            var st = parsed.status;
            var loc = parsed.headers['location'];
            if (followRedirects && loc && (st === 301 || st === 302 || st === 303 || st === 307 || st === 308) && attempt < 10) {
                var nextUrl = __absUrl(curUrl, loc);
                if (!nextUrl || nextUrl === curUrl) break;
                var crossOrigin = __urlOrigin(nextUrl) !== __urlOrigin(curUrl);
                if (st === 303 || ((st === 301 || st === 302) && curMethod === 'POST')) {
                    curMethod = 'GET';
                    curBody = '';
                    curHeaders = curHeaders.filter(function(h) { return h[0].toLowerCase() !== 'content-type'; });
                }
                if (crossOrigin) {
                    curHeaders = curHeaders.filter(function(h) {
                        var lk = h[0].toLowerCase();
                        return lk !== 'authorization' && lk !== 'cookie';
                    });
                }
                curUrl = nextUrl;
                hops++;
                continue;
            }
            break;
        }
        __lastHttpStatus = parsed.status || 0;
        __lastBodyBytes = parsed.bodyBytes;
        var ok = parsed.status >= 200 && parsed.status < 300;
        var respHeaders = __makeHeaders(parsed.headers);
        var finalUrl = parsed.headers['x-final-url'] || curUrl;
        var bodyBytes = parsed.bodyBytes;
        var decodedText = null;
        function getText() {
            if (decodedText === null) decodedText = __utf8Decode(bodyBytes);
            return decodedText;
        }
        var respObj = {
            ok: ok,
            status: parsed.status,
            statusText: parsed.statusText,
            url: finalUrl,
            redirected: hops > 0 || !!(parsed.headers['x-final-url'] && parsed.headers['x-final-url'] !== reqUrl),
            headers: respHeaders,
            text: function() { return Promise.resolve(getText()); },
            json: function() {
                try { return Promise.resolve(JSON.parse(getText())); }
                catch (e) { return Promise.reject(e); }
            },
            arrayBuffer: function() {
                return Promise.resolve(bodyBytes.slice().buffer);
            },
            blob: function() {
                return Promise.resolve({
                    size: bodyBytes.byteLength,
                    type: parsed.headers['content-type'] || 'application/octet-stream',
                    text: function() { return Promise.resolve(getText()); },
                    arrayBuffer: function() { return Promise.resolve(bodyBytes.slice().buffer); }
                });
            },
            clone: function() { return respObj; }
        };
        return Promise.resolve(respObj);
    } catch (e) {
        return Promise.reject(e);
    }
}
if (typeof globalThis.fetch === 'undefined') globalThis.fetch = __fetchApi;

function __fetchText(url, init) {
    return __fetchApi(url, init).then(function(r) { return r.text(); });
}

// --- Native Rust HTML5/CSS cheerio shim via holoHost.html* ---
// Op codes mirror crates/ext-js/src/html.rs
var HI_SELECT_FIRST = 0, HI_PARENT = 1, HI_NEXT_ELEM_SIB = 2, HI_PREV_ELEM_SIB = 3,
    HI_BODY = 4, HI_CLOSEST = 9, HI_HAS_ATTR = 11, HI_HAS_CLASS = 12, HI_IS_SELECTOR = 14,
    HI_ELEM_SIB_INDEX = 16, HI_REMOVE = 17, HI_EMPTY = 18, HI_REMOVE_ATTR = 19,
    HI_ADD_CLASS = 20, HI_REMOVE_CLASS = 21, HI_UNWRAP = 23;
var HL_SELECT = 0, HL_CHILDREN = 1, HL_PARENTS = 2, HL_PREV_ELEM_SIBS = 3,
    HL_NEXT_ELEM_SIBS = 4, HL_SIBLING_ELEMS = 5;
var HS_ATTR = 0, HS_TEXT = 2, HS_INNER_HTML = 7, HS_OUTER_HTML = 8, HS_TAG_NAME = 9,
    HS_VAL = 13, HS_SET_ATTR = 17, HS_SET_TEXT = 18, HS_SET_HTML = 19,
    HS_APPEND_HTML = 20, HS_PREPEND_HTML = 21, HS_BEFORE_HTML = 22, HS_AFTER_HTML = 23,
    HS_ATTRS_SERIALIZED = 24, HS_CHILD_NODES_SERIALIZED = 25,
    HS_NEXT_SIBLING_SERIALIZED = 26, HS_PREV_SIBLING_SERIALIZED = 27;

function __htmlIds(doc, node, op, a) {
    var arr = holoHost.htmlIds(doc, node, op, a || '');
    if (!arr || !arr.length) return [];
    var out = [];
    for (var i = 0; i < arr.length; i++) {
        var v = arr[i];
        if (v >= 0) out.push(v);
    }
    return out;
}

function __htmlStr(doc, node, op, a, b) {
    var s = holoHost.htmlStr(doc, node, op, a || '', b || '');
    return (s === null || s === undefined) ? undefined : s;
}

function __parseLenPrefixed(s) {
    var out = [];
    if (!s) return out;
    var pos = 0, len = s.length;
    while (pos < len) {
        var colon = s.indexOf(':', pos);
        if (colon < 0) break;
        var n = parseInt(s.slice(pos, colon), 10);
        if (!(n >= 0)) break;
        var start = colon + 1;
        out.push(s.slice(start, start + n));
        pos = start + n;
    }
    return out;
}

function __cheerioLoad(html, opts) {
    var src = String(html || '');
    if (opts && opts.xmlMode) {
        // html5ever treats non-void self-closing tags like `<item .../>` as open tags;
        // expand them so XML documents (EPUB OPF/container.xml, RSS) preserve sibling structure.
        src = src.replace(/<([A-Za-z][A-Za-z0-9:._-]*)(\s[^>]*?)?\s*\/>/g, function(_, tag, attrs) {
            return '<' + tag + (attrs || '') + '></' + tag + '>';
        });
    }
    var doc = holoHost.htmlParse(src, 0, -1, __HOLO_LN_META.site || '', 0);
    var root = holoHost.htmlInt(doc, 0, HI_BODY, '');
    if (root < 0) root = 0;

    // Canonical per-document Element wrapper cache so `new Set(toArray()).has(el)` preserves identity
    // while giving plugins real Cheerio/domhandler Element properties (`tagName`, `name`, `attribs`,
    // `nodeType`, `parent`, `next`, `prev`, `children`).
    var __nodes = {};
    function parseNodeRef(ref) {
        if (!ref) return null;
        var kind = ref.charAt(0);
        var rest = ref.slice(1);
        if (kind === 'E') {
            var nid = parseInt(rest, 10);
            return nid >= 0 ? nodeObj(nid) : null;
        }
        if (kind === 'T' || kind === 'D') {
            return { _holoText: rest, type: 'text', nodeType: 3, data: rest };
        }
        if (kind === 'C') {
            return { _holoComment: rest, type: 'comment', nodeType: 8, data: rest };
        }
        return null;
    }

    var __elemProto = {};
    Object.defineProperties(__elemProto, {
        type: { value: 'tag', enumerable: true },
        nodeType: { value: 1, enumerable: true },
        tagName: {
            enumerable: true,
            get: function() { return (__htmlStr(doc, this._holoNodeId, HS_TAG_NAME, '', '') || '').toLowerCase(); }
        },
        name: {
            enumerable: true,
            get: function() { return (__htmlStr(doc, this._holoNodeId, HS_TAG_NAME, '', '') || '').toLowerCase(); }
        },
        attribs: {
            enumerable: true,
            get: function() {
                var raw = __htmlStr(doc, this._holoNodeId, HS_ATTRS_SERIALIZED, '', '') || '';
                var parts = __parseLenPrefixed(raw);
                var map = {};
                for (var i = 0; i + 1 < parts.length; i += 2) map[parts[i]] = parts[i + 1];
                return map;
            }
        },
        parent: {
            enumerable: true,
            get: function() {
                var p = holoHost.htmlInt(doc, this._holoNodeId, HI_PARENT, '');
                return p > 0 ? nodeObj(p) : null;
            }
        },
        parentNode: {
            enumerable: true,
            get: function() { return this.parent; }
        },
        next: {
            enumerable: true,
            get: function() {
                return parseNodeRef(__htmlStr(doc, this._holoNodeId, HS_NEXT_SIBLING_SERIALIZED, '', ''));
            }
        },
        nextSibling: {
            enumerable: true,
            get: function() { return this.next; }
        },
        prev: {
            enumerable: true,
            get: function() {
                return parseNodeRef(__htmlStr(doc, this._holoNodeId, HS_PREV_SIBLING_SERIALIZED, '', ''));
            }
        },
        previousSibling: {
            enumerable: true,
            get: function() { return this.prev; }
        },
        nextElementSibling: {
            enumerable: true,
            get: function() {
                var n = holoHost.htmlInt(doc, this._holoNodeId, HI_NEXT_ELEM_SIB, '');
                return n >= 0 ? nodeObj(n) : null;
            }
        },
        previousElementSibling: {
            enumerable: true,
            get: function() {
                var n = holoHost.htmlInt(doc, this._holoNodeId, HI_PREV_ELEM_SIB, '');
                return n >= 0 ? nodeObj(n) : null;
            }
        },
        children: {
            enumerable: true,
            get: function() {
                var raw = __htmlStr(doc, this._holoNodeId, HS_CHILD_NODES_SERIALIZED, '', '') || '';
                var parts = __parseLenPrefixed(raw);
                var out = [];
                for (var i = 0; i < parts.length; i++) {
                    var node = parseNodeRef(parts[i]);
                    if (node) out.push(node);
                }
                return out;
            }
        },
        childNodes: {
            enumerable: true,
            get: function() { return this.children; }
        },
        firstChild: {
            enumerable: true,
            get: function() { var c = this.children; return c.length ? c[0] : null; }
        },
        lastChild: {
            enumerable: true,
            get: function() { var c = this.children; return c.length ? c[c.length - 1] : null; }
        }
    });

    function nodeObj(id) {
        var existing = __nodes[id];
        if (existing) return existing;
        var el = Object.create(__elemProto);
        el._holoNodeId = id;
        __nodes[id] = el;
        return el;
    }

    function itemNodeId(it) {
        if (typeof it === 'number') return it >= 0 ? it : -1;
        if (it && typeof it._holoNodeId === 'number') return it._holoNodeId;
        return -1;
    }

    function wrap(rawItems, prevObj) {
        var items = [];
        var uniq = [];
        var seen = {};
        for (var i = 0; i < rawItems.length; i++) {
            var it = rawItems[i];
            if (typeof it === 'number') {
                if (it >= 0 && !seen[it]) {
                    seen[it] = true;
                    uniq.push(it);
                    items.push(nodeObj(it));
                }
            } else if (it && typeof it._holoNodeId === 'number') {
                var id = it._holoNodeId;
                if (id >= 0 && !seen[id]) {
                    seen[id] = true;
                    uniq.push(id);
                    items.push(nodeObj(id));
                }
            } else if (it && typeof it === 'object' && (it._holoText !== undefined || it._holoComment !== undefined)) {
                items.push(it);
            }
        }
        var obj = {
            _ids: uniq,
            _items: items,
            _prev: prevObj || null,
            length: items.length
        };
        for (var j = 0; j < items.length; j++) obj[j] = items[j];

        obj.find = function(sel) {
            var out = [];
            for (var k = 0; k < uniq.length; k++) {
                var sub = __htmlIds(doc, uniq[k], HL_SELECT, String(sel));
                for (var m = 0; m < sub.length; m++) out.push(sub[m]);
            }
            return wrap(out, obj);
        };
        obj.text = function(val) {
            if (val !== undefined) {
                for (var k = 0; k < uniq.length; k++) __htmlStr(doc, uniq[k], HS_SET_TEXT, String(val), '');
                return obj;
            }
            var parts = [];
            for (var k = 0; k < items.length; k++) {
                var it = items[k];
                if (it._holoText !== undefined) {
                    if (it._holoText) parts.push(it._holoText);
                } else if (typeof it._holoNodeId === 'number') {
                    var t = __htmlStr(doc, it._holoNodeId, HS_TEXT, '', '');
                    if (t) parts.push(t);
                }
            }
            return parts.join('');
        };
        obj.html = function(val) {
            if (val !== undefined) {
                for (var k = 0; k < uniq.length; k++) __htmlStr(doc, uniq[k], HS_SET_HTML, String(val), '');
                return obj;
            }
            if (uniq.length === 0) return null;
            var h = __htmlStr(doc, uniq[0], HS_INNER_HTML, '', '');
            return h === undefined ? '' : h;
        };
        obj.attr = function(k, v) {
            if (k === undefined) {
                return uniq.length ? nodeObj(uniq[0]).attribs : undefined;
            }
            if (typeof k === 'object' && k !== null) {
                var ks = Object.keys(k);
                for (var i = 0; i < uniq.length; i++) {
                    for (var ki = 0; ki < ks.length; ki++) {
                        __htmlStr(doc, uniq[i], HS_SET_ATTR, String(ks[ki]), String(k[ks[ki]]));
                    }
                }
                return obj;
            }
            if (v !== undefined) {
                for (var i = 0; i < uniq.length; i++) __htmlStr(doc, uniq[i], HS_SET_ATTR, String(k), String(v));
                return obj;
            }
            if (uniq.length === 0) return undefined;
            if (holoHost.htmlInt(doc, uniq[0], HI_HAS_ATTR, String(k)) !== 1) return undefined;
            var val = __htmlStr(doc, uniq[0], HS_ATTR, String(k), '');
            return val === undefined ? '' : val;
        };
        obj.removeAttr = function(k) {
            for (var i = 0; i < uniq.length; i++) holoHost.htmlInt(doc, uniq[i], HI_REMOVE_ATTR, String(k));
            return obj;
        };
        obj.addClass = function(c) {
            for (var i = 0; i < uniq.length; i++) holoHost.htmlInt(doc, uniq[i], HI_ADD_CLASS, String(c));
            return obj;
        };
        obj.removeClass = function(c) {
            for (var i = 0; i < uniq.length; i++) holoHost.htmlInt(doc, uniq[i], HI_REMOVE_CLASS, String(c));
            return obj;
        };
        obj.data = function(k) {
            if (k === undefined) {
                if (!uniq.length) return {};
                var a = nodeObj(uniq[0]).attribs;
                var d = {};
                var ks = Object.keys(a);
                for (var i = 0; i < ks.length; i++) {
                    if (ks[i].indexOf('data-') === 0) {
                        var camel = ks[i].slice(5).replace(/-([a-z])/g, function(_, ch) { return ch.toUpperCase(); });
                        d[camel] = a[ks[i]];
                    }
                }
                return d;
            }
            var dk = 'data-' + String(k).replace(/([A-Z])/g, '-$1').toLowerCase();
            return obj.attr(dk);
        };
        obj.prop = function(k, v) {
            if (k === 'tagName' || k === 'nodeName') {
                return uniq.length ? (__htmlStr(doc, uniq[0], HS_TAG_NAME, '', '') || '').toUpperCase() : undefined;
            }
            if (k === 'outerHTML') return uniq.length ? (__htmlStr(doc, uniq[0], HS_OUTER_HTML, '', '') || '') : undefined;
            if (k === 'innerHTML') return obj.html();
            if (k === 'innerText' || k === 'textContent') return obj.text();
            return obj.attr(k, v);
        };
        obj.val = function() {
            if (uniq.length === 0) return undefined;
            return __htmlStr(doc, uniq[0], HS_VAL, '', '');
        };
        obj.each = function(fn) {
            for (var i = 0; i < items.length; i++) {
                if (fn.call(items[i], i, items[i]) === false) break;
            }
            return obj;
        };
        obj.map = function(fn) {
            var res = [];
            for (var i = 0; i < items.length; i++) {
                var v = fn.call(items[i], i, items[i]);
                if (v !== null && v !== undefined) {
                    if (Array.isArray(v)) {
                        for (var vi = 0; vi < v.length; vi++) res.push(v[vi]);
                    } else {
                        res.push(v);
                    }
                }
            }
            res.get = function(idx) {
                if (idx === undefined) return res.slice();
                return idx < 0 ? res[res.length + idx] : res[idx];
            };
            res.toArray = function() { return res.slice(); };
            return res;
        };
        obj.get = function(i) {
            if (i === undefined) return items.slice();
            return i < 0 ? items[items.length + i] : items[i];
        };
        obj.toArray = function() { return items.slice(); };
        obj.first = function() { return wrap(items.length ? [items[0]] : [], obj); };
        obj.last = function() { return wrap(items.length ? [items[items.length - 1]] : [], obj); };
        obj.eq = function(i) {
            var idx = i < 0 ? items.length + i : i;
            return wrap((idx >= 0 && idx < items.length) ? [items[idx]] : [], obj);
        };
        obj.children = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var cs = __htmlIds(doc, uniq[i], HL_CHILDREN, '');
                for (var c = 0; c < cs.length; c++) {
                    if (!sel || holoHost.htmlInt(doc, cs[c], HI_IS_SELECTOR, String(sel)) === 1) out.push(cs[c]);
                }
            }
            return wrap(out, obj);
        };
        obj.contents = function() {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var cs = nodeObj(uniq[i]).children;
                for (var c = 0; c < cs.length; c++) out.push(cs[c]);
            }
            return wrap(out, obj);
        };
        obj.parent = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var p = holoHost.htmlInt(doc, uniq[i], HI_PARENT, '');
                if (p >= 0 && (!sel || holoHost.htmlInt(doc, p, HI_IS_SELECTOR, String(sel)) === 1)) out.push(p);
            }
            return wrap(out, obj);
        };
        obj.parents = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var ps = __htmlIds(doc, uniq[i], HL_PARENTS, '');
                for (var p = 0; p < ps.length; p++) {
                    if (!sel || holoHost.htmlInt(doc, ps[p], HI_IS_SELECTOR, String(sel)) === 1) out.push(ps[p]);
                }
            }
            return wrap(out, obj);
        };
        obj.parentsUntil = function(sel, filterSel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var ps = __htmlIds(doc, uniq[i], HL_PARENTS, '');
                for (var p = 0; p < ps.length; p++) {
                    if (sel && holoHost.htmlInt(doc, ps[p], HI_IS_SELECTOR, String(sel)) === 1) break;
                    if (!filterSel || holoHost.htmlInt(doc, ps[p], HI_IS_SELECTOR, String(filterSel)) === 1) out.push(ps[p]);
                }
            }
            return wrap(out, obj);
        };
        obj.next = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var n = holoHost.htmlInt(doc, uniq[i], HI_NEXT_ELEM_SIB, '');
                if (n >= 0 && (!sel || holoHost.htmlInt(doc, n, HI_IS_SELECTOR, String(sel)) === 1)) out.push(n);
            }
            return wrap(out, obj);
        };
        obj.prev = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var n = holoHost.htmlInt(doc, uniq[i], HI_PREV_ELEM_SIB, '');
                if (n >= 0 && (!sel || holoHost.htmlInt(doc, n, HI_IS_SELECTOR, String(sel)) === 1)) out.push(n);
            }
            return wrap(out, obj);
        };
        obj.siblings = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var ss = __htmlIds(doc, uniq[i], HL_SIBLING_ELEMS, '');
                for (var s = 0; s < ss.length; s++) {
                    if (!sel || holoHost.htmlInt(doc, ss[s], HI_IS_SELECTOR, String(sel)) === 1) out.push(ss[s]);
                }
            }
            return wrap(out, obj);
        };
        obj.closest = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var c = holoHost.htmlInt(doc, uniq[i], HI_CLOSEST, String(sel));
                if (c >= 0) out.push(c);
            }
            return wrap(out, obj);
        };
        obj.remove = function(sel) {
            for (var i = 0; i < uniq.length; i++) {
                if (!sel || holoHost.htmlInt(doc, uniq[i], HI_IS_SELECTOR, String(sel)) === 1) {
                    holoHost.htmlInt(doc, uniq[i], HI_REMOVE, '');
                }
            }
            return obj;
        };
        obj.unwrap = function() {
            for (var i = 0; i < uniq.length; i++) holoHost.htmlInt(doc, uniq[i], HI_UNWRAP, '');
            return obj;
        };
        obj.empty = function() {
            for (var i = 0; i < uniq.length; i++) holoHost.htmlInt(doc, uniq[i], HI_EMPTY, '');
            return obj;
        };
        obj.hasClass = function(c) {
            return uniq.length > 0 && holoHost.htmlInt(doc, uniq[0], HI_HAS_CLASS, String(c)) === 1;
        };
        obj.is = function(sel) {
            if (typeof sel === 'function') {
                for (var i = 0; i < items.length; i++) {
                    if (sel.call(items[i], i, items[i])) return true;
                }
                return false;
            }
            return uniq.length > 0 && holoHost.htmlInt(doc, uniq[0], HI_IS_SELECTOR, String(sel)) === 1;
        };
        obj.has = function(sel) {
            var out = [];
            var s = String(sel || '');
            for (var i = 0; i < uniq.length; i++) {
                var sub = __htmlIds(doc, uniq[i], HL_SELECT, s);
                if (sub.length > 0) out.push(uniq[i]);
            }
            return wrap(out, obj);
        };
        obj.filter = function(selOrFn) {
            var out = [];
            for (var i = 0; i < items.length; i++) {
                var it = items[i];
                var keep;
                if (typeof selOrFn === 'function') {
                    keep = !!selOrFn.call(it, i, it);
                } else {
                    var nid = itemNodeId(it);
                    keep = nid >= 0 && holoHost.htmlInt(doc, nid, HI_IS_SELECTOR, String(selOrFn)) === 1;
                }
                if (keep) out.push(it);
            }
            return wrap(out, obj);
        };
        obj.not = function(sel) {
            var out = [];
            for (var i = 0; i < items.length; i++) {
                var it = items[i];
                var skip;
                if (typeof sel === 'function') {
                    skip = !!sel.call(it, i, it);
                } else {
                    var nid = itemNodeId(it);
                    skip = nid >= 0 && holoHost.htmlInt(doc, nid, HI_IS_SELECTOR, String(sel)) === 1;
                }
                if (!skip) out.push(it);
            }
            return wrap(out, obj);
        };
        obj.end = function() { return obj._prev || wrap([], null); };
        obj.addBack = function(sel) {
            var prev = obj._prev ? (sel ? obj._prev.filter(sel)._items : obj._prev._items) : [];
            return wrap(items.concat(prev), obj);
        };
        obj.andSelf = obj.addBack;
        obj.slice = function(start, end) { return wrap(items.slice(start, end), obj); };
        obj.clone = function() { return wrap(items.slice(), obj); };
        obj.index = function() {
            return uniq.length ? holoHost.htmlInt(doc, uniq[0], HI_ELEM_SIB_INDEX, '') : -1;
        };
        obj.add = function(sel) {
            var extra = $(sel)._items || [];
            return wrap(items.concat(extra), obj);
        };
        obj.nextAll = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var ns = __htmlIds(doc, uniq[i], HL_NEXT_ELEM_SIBS, '');
                for (var j = 0; j < ns.length; j++) {
                    if (!sel || holoHost.htmlInt(doc, ns[j], HI_IS_SELECTOR, String(sel)) === 1) out.push(ns[j]);
                }
            }
            return wrap(out, obj);
        };
        obj.prevAll = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var ps = __htmlIds(doc, uniq[i], HL_PREV_ELEM_SIBS, '');
                for (var j = 0; j < ps.length; j++) {
                    if (!sel || holoHost.htmlInt(doc, ps[j], HI_IS_SELECTOR, String(sel)) === 1) out.push(ps[j]);
                }
            }
            return wrap(out, obj);
        };
        obj.nextUntil = function(sel, filterSel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var ns = __htmlIds(doc, uniq[i], HL_NEXT_ELEM_SIBS, '');
                for (var j = 0; j < ns.length; j++) {
                    if (sel && holoHost.htmlInt(doc, ns[j], HI_IS_SELECTOR, String(sel)) === 1) break;
                    if (!filterSel || holoHost.htmlInt(doc, ns[j], HI_IS_SELECTOR, String(filterSel)) === 1) out.push(ns[j]);
                }
            }
            return wrap(out, obj);
        };
        obj.prevUntil = function(sel, filterSel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var ps = __htmlIds(doc, uniq[i], HL_PREV_ELEM_SIBS, '');
                for (var j = 0; j < ps.length; j++) {
                    if (sel && holoHost.htmlInt(doc, ps[j], HI_IS_SELECTOR, String(sel)) === 1) break;
                    if (!filterSel || holoHost.htmlInt(doc, ps[j], HI_IS_SELECTOR, String(filterSel)) === 1) out.push(ps[j]);
                }
            }
            return wrap(out, obj);
        };
        obj.append = function(h) {
            var s = (h && h._items) ? $.html(h) : String(h || '');
            for (var i = 0; i < uniq.length; i++) __htmlStr(doc, uniq[i], HS_APPEND_HTML, s, '');
            return obj;
        };
        obj.prepend = function(h) {
            var s = (h && h._items) ? $.html(h) : String(h || '');
            for (var i = 0; i < uniq.length; i++) __htmlStr(doc, uniq[i], HS_PREPEND_HTML, s, '');
            return obj;
        };
        obj.before = function(h) {
            var s = (h && h._items) ? $.html(h) : String(h || '');
            for (var i = 0; i < uniq.length; i++) __htmlStr(doc, uniq[i], HS_BEFORE_HTML, s, '');
            return obj;
        };
        obj.after = function(h) {
            var s = (h && h._items) ? $.html(h) : String(h || '');
            for (var i = 0; i < uniq.length; i++) __htmlStr(doc, uniq[i], HS_AFTER_HTML, s, '');
            return obj;
        };
        obj.replaceWith = function(h) {
            var s = (h && h._items) ? $.html(h) : String(h || '');
            for (var i = 0; i < uniq.length; i++) {
                __htmlStr(doc, uniq[i], HS_BEFORE_HTML, s, '');
                holoHost.htmlInt(doc, uniq[i], HI_REMOVE, '');
            }
            return obj;
        };
        return obj;
    }

    function $(sel, ctx) {
        if (sel === null || sel === undefined || sel === '') return wrap([], null);
        if (typeof sel === 'number') return wrap([sel], null);
        if (typeof sel === 'object') {
            if (sel._items) return sel;
            if (typeof sel._holoNodeId === 'number' || sel._holoText !== undefined || sel._holoComment !== undefined) {
                return wrap([sel], null);
            }
            if (Array.isArray(sel)) return wrap(sel, null);
            return wrap([], null);
        }
        if (typeof sel !== 'string') return wrap([], null);
        // Search from document root (0) by default so $("body"), $("head"), $("title"), and $("meta") all match.
        var base = 0;
        if (typeof ctx === 'number') base = ctx;
        else if (ctx && typeof ctx._holoNodeId === 'number') base = ctx._holoNodeId;
        else if (ctx && ctx._ids && ctx._ids.length) base = ctx._ids[0];
        else if (typeof ctx === 'string') {
            var ctxIds = __htmlIds(doc, 0, HL_SELECT, ctx);
            if (ctxIds.length) base = ctxIds[0];
        }
        return wrap(__htmlIds(doc, base, HL_SELECT, sel), null);
    }
    $.html = function(el) {
        if (el === undefined) return __htmlStr(doc, root, HS_INNER_HTML, '', '') || '';
        if (typeof el === 'number') return (el >= 0 ? __htmlStr(doc, el, HS_OUTER_HTML, '', '') : '') || '';
        if (el && typeof el._holoNodeId === 'number') return __htmlStr(doc, el._holoNodeId, HS_OUTER_HTML, '', '') || '';
        if (el && el._holoText !== undefined) return el._holoText;
        if (el && el._items) {
            var out = '';
            for (var i = 0; i < el._items.length; i++) out += $.html(el._items[i]);
            return out;
        }
        return '';
    };
    $.root = function() { return wrap([root], null); };
    $.text = function(el) {
        if (el !== undefined) return $(el).text();
        return __htmlStr(doc, root, HS_TEXT, '', '') || '';
    };
    $.load = __cheerioLoad;
    return $;
}

// --- Lightweight htmlparser2 streaming Parser ---
var __VOID_ELEMENTS = {
    area: true, base: true, basefont: true, br: true, col: true, command: true,
    embed: true, frame: true, hr: true, img: true, input: true, isindex: true,
    keygen: true, link: true, meta: true, param: true, source: true, track: true, wbr: true
};
function __HtmlParser2(handlers) {
    this._h = handlers || {};
    this._buf = '';
    this._paused = false;
}
__HtmlParser2.prototype.isVoidElement = function(name) {
    return !!__VOID_ELEMENTS[String(name || '').toLowerCase()];
};
__HtmlParser2.prototype.pause = function() { this._paused = true; };
__HtmlParser2.prototype.resume = function() { this._paused = false; };
__HtmlParser2.prototype.reset = function() { this._buf = ''; this._paused = false; };
__HtmlParser2.prototype.write = function(chunk) {
    this._buf += String(chunk || '');
};
__HtmlParser2.prototype.parseComplete = function(chunk) {
    this.reset();
    this.write(chunk);
    this.end();
};
__HtmlParser2.prototype.end = function(chunk) {
    if (chunk !== undefined) this.write(chunk);
    var s = this._buf, h = this._h, i = 0, len = s.length, textStart = 0;
    var sLow = null;
    while (i < len && !this._paused) {
        var lt = s.indexOf('<', i);
        if (lt < 0) break;
        if (lt > textStart && h.ontext) {
            h.ontext(__decodeEntities(s.slice(textStart, lt)));
            if (this._paused) break;
        }
        if (s.slice(lt, lt + 4) === '<!--') {
            var ce = s.indexOf('-->', lt + 4);
            i = ce >= 0 ? ce + 3 : len;
            textStart = i;
            continue;
        }
        var gt = s.indexOf('>', lt + 1);
        if (gt < 0) break;
        var inside = s.slice(lt + 1, gt).trim();
        i = gt + 1;
        textStart = i;
        if (!inside) continue;
        if (inside[0] === '/') {
            var cname = inside.slice(1).split(/\s/)[0].toLowerCase();
            if (h.onclosetag) h.onclosetag(cname);
            continue;
        }
        if (inside[0] === '!' || inside[0] === '?') continue;
        var selfClose = inside[inside.length - 1] === '/';
        if (selfClose) inside = inside.slice(0, -1).trim();
        var sp = inside.search(/\s/);
        var name = (sp >= 0 ? inside.slice(0, sp) : inside).toLowerCase();
        var attrStr = sp >= 0 ? inside.slice(sp + 1) : '';
        var attribs = {};
        var re = /([a-zA-Z0-9_:\-]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?/g, m;
        while ((m = re.exec(attrStr)) !== null) {
            attribs[m[1].toLowerCase()] = __decodeEntities(m[2] !== undefined ? m[2] : (m[3] !== undefined ? m[3] : (m[4] !== undefined ? m[4] : '')));
        }
        if (h.onopentag) h.onopentag(name, attribs);
        if (this._paused) break;
        if (selfClose || __VOID_ELEMENTS[name]) {
            if (h.onclosetag) h.onclosetag(name);
        } else if (name === 'script' || name === 'style') {
            // Match htmlparser2 raw-text mode: emit inner script/style body verbatim to ontext,
            // then close tag (needed by plugins such as LNMTL that parse inline script JSON).
            if (sLow === null) sLow = s.toLowerCase();
            var closeNeedle = '</' + name;
            var closeAt = sLow.indexOf(closeNeedle, i);
            var rawEnd = closeAt >= 0 ? closeAt : len;
            if (rawEnd > i && h.ontext) {
                h.ontext(s.slice(i, rawEnd));
                if (this._paused) break;
            }
            if (closeAt >= 0) {
                var closeGt = s.indexOf('>', closeAt + closeNeedle.length);
                i = closeGt >= 0 ? closeGt + 1 : len;
                textStart = i;
                if (h.onclosetag) h.onclosetag(name);
            } else {
                i = len;
                textStart = len;
            }
        }
    }
    if (!this._paused && textStart < len && h.ontext) h.ontext(__decodeEntities(s.slice(textStart)));
    if (h.onend) h.onend();
    this._buf = '';
};

// --- Storage backed by holoHost.prefGet / prefSet ---
var __lnStorage = {
    get: function(key) {
        var n = holoHost.prefGet('ln:' + String(key));
        if (n < 0) return undefined;
        var raw = holoHost.takeText(n);
        try { return JSON.parse(raw); } catch (_) { return raw; }
    },
    set: function(key, val) {
        holoHost.prefSet('ln:' + String(key), val === undefined ? null : JSON.stringify(val));
    },
    delete: function(key) {
        holoHost.prefSet('ln:' + String(key), null);
    },
    clearAll: function() {}
};

// --- Lightweight dayjs shim (supports both CJS `dayjs(...)` and TS `__importDefault(dayjs).default(...)`) ---
var __MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
function __pad2(n) { return n < 10 ? '0' + n : String(n); }
function __dayjsWrap(ms) {
    var d = new Date(ms);
    var valid = !isNaN(d.getTime());
    function shift(delta, unit) {
        if (!valid) return __dayjsWrap(NaN);
        var n = Number(delta) || 0;
        var u = String(unit || '').toLowerCase().replace(/s$/, '');
        var nd = new Date(d.getTime());
        if (u === 'millisecond' || u === 'ms') nd.setTime(nd.getTime() + n);
        else if (u === 'second' || u === 's') nd.setTime(nd.getTime() + n * 1000);
        else if (u === 'minute' || u === 'm') nd.setTime(nd.getTime() + n * 60000);
        else if (u === 'hour' || u === 'h') nd.setTime(nd.getTime() + n * 3600000);
        else if (u === 'day' || u === 'd') nd.setDate(nd.getDate() + n);
        else if (u === 'week' || u === 'w') nd.setDate(nd.getDate() + n * 7);
        else if (u === 'month' || u === 'M') nd.setMonth(nd.getMonth() + n);
        else if (u === 'year' || u === 'y') nd.setFullYear(nd.getFullYear() + n);
        return __dayjsWrap(nd.getTime());
    }
    var obj = {
        valueOf: function() { return valid ? d.getTime() : NaN; },
        unix: function() { return valid ? Math.floor(d.getTime() / 1000) : NaN; },
        isValid: function() { return valid; },
        toISOString: function() { return valid ? d.toISOString() : ''; },
        toDate: function() { return d; },
        subtract: function(n, unit) { return shift(-(Number(n) || 0), unit); },
        add: function(n, unit) { return shift(Number(n) || 0, unit); },
        year: function() { return valid ? d.getFullYear() : NaN; },
        month: function() { return valid ? d.getMonth() : NaN; },
        date: function() { return valid ? d.getDate() : NaN; },
        format: function(fmt) {
            if (!valid) return 'Invalid Date';
            if (!fmt) return d.toISOString();
            if (fmt === 'LL') return __MONTHS[d.getMonth()] + ' ' + d.getDate() + ', ' + d.getFullYear();
            if (fmt === 'LLL') return __MONTHS[d.getMonth()] + ' ' + d.getDate() + ', ' + d.getFullYear() + ' ' + __pad2(d.getHours()) + ':' + __pad2(d.getMinutes());
            return String(fmt)
                .replace(/YYYY/g, String(d.getFullYear()))
                .replace(/YY/g, String(d.getFullYear()).slice(-2))
                .replace(/MMMM/g, __MONTHS[d.getMonth()])
                .replace(/MMM/g, __MONTHS[d.getMonth()].slice(0, 3))
                .replace(/MM/g, __pad2(d.getMonth() + 1))
                .replace(/DD/g, __pad2(d.getDate()))
                .replace(/HH/g, __pad2(d.getHours()))
                .replace(/mm/g, __pad2(d.getMinutes()))
                .replace(/ss/g, __pad2(d.getSeconds()));
        }
    };
    return obj;
}
function __dayjs(input) {
    if (input === undefined || input === null) return __dayjsWrap(holoHost.nowMs());
    if (typeof input === 'number') return __dayjsWrap(input);
    if (input instanceof Date) return __dayjsWrap(input.getTime());
    if (typeof input === 'object' && typeof input.valueOf === 'function') return __dayjsWrap(input.valueOf());
    return __dayjsWrap(Date.parse(String(input)));
}
__dayjs.default = __dayjs;
__dayjs.extend = function() { return __dayjs; };
__dayjs.utc = __dayjs;
__dayjs.unix = function(sec) { return __dayjsWrap((Number(sec) || 0) * 1000); };

// --- @libs/pluginError (matches LNReader v3.0.0 runtime contract) ---
var __NovelStatus = {
    Unknown: 'Unknown',
    Ongoing: 'Ongoing',
    Completed: 'Completed',
    Licensed: 'Licensed',
    PublishingFinished: 'Publishing Finished',
    Cancelled: 'Cancelled',
    OnHiatus: 'On Hiatus',
    STUB: 'STUB',
    Inactive: 'Inactive'
};
var __PluginError = {
    Captcha: 'Captcha error, please open in webview',
    Cloudflare: 'Cloudflare is blocking requests. Try again later.',
    RateLimited: 'Too many requests (429). Please try again later.',
    NotFound: 'Content not found (404), it may have been removed from this source.',
    NovelNotFound: 'Novel not found (404), it may have been removed from this source.',
    ChapterNotFound: 'Chapter not found (404), it may have been removed from this source.',
    AuthRequired: 'Authentication required. Please log in via WebView.',
    EmptyContent: 'No readable content was found.',
    InvalidResponse: 'Invalid response from source.',
    NetworkError: 'Could not reach site, please try to open in webview.'
};
var __peCodes = Object.keys(__PluginError).map(function(k) { return __PluginError[k]; });
var __peHttpMap = {
    401: __PluginError.AuthRequired,
    403: __PluginError.Cloudflare,
    404: __PluginError.NotFound,
    429: __PluginError.RateLimited,
    503: __PluginError.Cloudflare
};
var __peChallengeTitles = [
    'bot verification', 'you are being redirected...', 'un instant...',
    'one moment...', 'just a moment...', 'redirecting...', 'attention required! | cloudflare'
];
function __createPluginError(code, opts) {
    var msg = (opts && opts.message) || code;
    var err = new Error(msg);
    err.name = 'PluginError';
    err.code = code;
    if (opts && opts.status !== undefined) err.status = opts.status;
    if (opts && opts.url !== undefined) err.url = opts.url;
    return err;
}
function __httpError(status, msg, url) {
    var code = __peHttpMap[status] || __PluginError.NetworkError;
    var defMsg = (code === __PluginError.NetworkError && status)
        ? ('Could not reach site (' + status + '), please try to open in webview.')
        : code;
    return __createPluginError(code, { status: status, message: msg || defMsg, url: url });
}
function __peDomain(u) {
    var m = String(u || '').match(/^https?:\/\/([^/?#]+)/i);
    var host = (m ? m[1] : '').toLowerCase().replace(/^www\./, '');
    if (!host) return '';
    var parts = host.split('.');
    if (parts.length > 1) parts.pop();
    return parts.join('.');
}
function __isChallengeHtml(html, reqUrl, finalUrl) {
    if (finalUrl && /^https?:\/\/(?:play\.google\.com|apps\.apple\.com)(?:[/?#]|$)/i.test(finalUrl)) return false;
    if (reqUrl && finalUrl) {
        var d1 = __peDomain(reqUrl), d2 = __peDomain(finalUrl);
        if (d1 && d2 && d1 !== d2) return true;
    }
    var m = String(html || '').match(/<title[^>]*>([^<]*)<\/title>/i);
    var title = m ? m[1].trim().toLowerCase() : '';
    return !!title && (__peChallengeTitles.indexOf(title) !== -1 || /\bcloudflare\b/i.test(title));
}
var __pluginErrorMod = {
    __esModule: true,
    NovelStatus: __NovelStatus,
    PluginError: __PluginError,
    createPluginError: __createPluginError,
    httpError: __httpError,
    checkResponse: function(res, opts) {
        if (res.ok || (opts && opts.search && res.status === 404)) return res;
        if (res.status === 404 && opts && opts.notFoundCode) {
            throw __createPluginError(opts.notFoundCode, { status: res.status, message: opts.message, url: res.url });
        }
        throw __httpError(res.status, opts && opts.message, res.url);
    },
    isChallengeHtml: __isChallengeHtml,
    assertNoChallenge: function(html, reqUrl, finalUrl, msg) {
        if (finalUrl && /^https?:\/\/(?:play\.google\.com|apps\.apple\.com)(?:[/?#]|$)/i.test(finalUrl)) {
            throw __createPluginError(__PluginError.InvalidResponse, { message: msg || 'Site redirected to an app store.', url: finalUrl });
        }
        if (__isChallengeHtml(html, reqUrl, finalUrl)) {
            throw __createPluginError(__PluginError.Captcha, { status: 403, message: msg, url: finalUrl || reqUrl });
        }
    },
    isPluginError: function(err) {
        return (err instanceof Error) && typeof err.code === 'string' && __peCodes.indexOf(err.code) !== -1;
    }
};

var __modules = {
    '@libs/fetch': {
        fetchApi: __fetchApi,
        fetchText: __fetchText,
        fetchProto: function() { return Promise.reject(new Error('fetchProto not supported')); },
        fetchFile: function() { return Promise.reject(new Error('fetchFile not supported')); }
    },
    'cheerio': { load: __cheerioLoad, default: { load: __cheerioLoad } },
    'htmlparser2': { Parser: __HtmlParser2 },
    '@libs/novelStatus': {
        NovelStatus: __NovelStatus
    },
    '@libs/pluginError': __pluginErrorMod,
    '@libs/aes': {
        gcm: function() { throw new Error('AES-GCM decryption not supported in this build'); },
        cbc: function() { throw new Error('AES-CBC decryption not supported in this build'); }
    },
    '@libs/filterInputs': {
        FilterTypes: {
            Picker: 'Picker',
            CheckboxGroup: 'Checkbox',
            TextInput: 'Text',
            Switch: 'Switch',
            ExcludableCheckboxGroup: 'XCheckbox',
            XCheckboxGroup: 'XCheckbox'
        }
    },
    '@libs/storage': { storage: __lnStorage, localStorage: __lnStorage, sessionStorage: __lnStorage },
    '@libs/defaultCover': { defaultCover: '' },
    '@libs/isAbsoluteUrl': { isUrlAbsolute: function(u) { return /^https?:\/\//i.test(u || ''); } },
    'dayjs': __dayjs,
    'urlencode': function(s) { return encodeURIComponent(String(s || '')); }
};

function __holoLnRequire(mod) {
    if (Object.prototype.hasOwnProperty.call(__modules, mod)) return __modules[mod];
    if (typeof mod === 'string' && mod.indexOf('dayjs/plugin/') === 0) return function() {};
    throw new Error('LNReader module not supported: ' + mod);
}
"#;

const LNREADER_SHIM_TAIL: &str = r#"
var __exp = __holoLnModule.exports;
var __plugin = (__exp && __exp.default) ? __exp.default : __exp;
var __lastNovel = { path: '', data: null, at: 0 };

function __mapStatus(s) {
    switch (String(s || '').trim().toLowerCase()) {
        case 'ongoing': return 1;
        case 'completed': return 2;
        case 'licensed': return 3;
        case 'publishing finished': return 4;
        case 'cancelled': case 'canceled': return 5;
        case 'on hiatus': case 'hiatus': return 6;
        default: return 0;
    }
}

function __parseReleaseMs(v) {
    if (!v) return 0;
    if (typeof v === 'number') return isFinite(v) ? Math.floor(v) : 0;
    var parsed = Date.parse(String(v));
    return isNaN(parsed) ? 0 : parsed;
}

function __defaultFilters() {
    var src = (__plugin && __plugin.filters && typeof __plugin.filters === 'object') ? __plugin.filters : {};
    var out = {};
    var keys = Object.keys(src);
    for (var i = 0; i < keys.length; i++) {
        var k = keys[i];
        var f = src[k];
        if (!f || typeof f !== 'object') {
            out[k] = f;
            continue;
        }
        var copy = {};
        var fks = Object.keys(f);
        for (var j = 0; j < fks.length; j++) {
            var fk = fks[j];
            var fv = f[fk];
            if (Array.isArray(fv)) copy[fk] = fv.slice();
            else if (fv && typeof fv === 'object') copy[fk] = Object.assign({}, fv);
            else copy[fk] = fv;
        }
        out[k] = copy;
    }
    return out;
}

function __getNovelCached(path) {
    var now = holoHost.nowMs();
    if (__lastNovel.path === path && __lastNovel.data && (now - __lastNovel.at) < 30000) {
        return Promise.resolve(__lastNovel.data);
    }
    var fn = (typeof __plugin.parseNovel === 'function')
        ? __plugin.parseNovel
        : __plugin.parseNovelAndChapters;
    return Promise.resolve(fn.call(__plugin, path)).then(function(data) {
        __lastNovel = { path: path, data: data || {}, at: holoHost.nowMs() };
        return __lastNovel.data;
    });
}

function __formatFeed(list) {
    var arr = Array.isArray(list) ? list : [];
    var out = 'OK\nhasNextPage\t' + (arr.length > 0 ? 'true' : 'false') + '\n';
    for (var i = 0; i < arr.length; i++) {
        var it = arr[i];
        if (!it || !it.path) continue;
        var cover = __absUrl(__plugin.site || __HOLO_LN_META.site, it.cover || '');
        out += __esc(it.path) + '\t' + __esc(it.name || '') + '\t' + __esc(cover) + '\n';
    }
    return out;
}

function __handleCmd(rawCmd) {
    var tabParts = rawCmd.split('\t');
    var head = tabParts[0];
    var sp = head.split(' ');
    var word = sp[0];
    var rest = head.slice(word.length).trim();

    if (word === 'version') {
        return Promise.resolve('OK\n3\n');
    }
    if (word === 'sources') {
        var site = __plugin.site || __HOLO_LN_META.site || '';
        return Promise.resolve(
            'OK\n' + __HOLO_LN_META.sourceId + '\t' + __esc(__HOLO_LN_META.lang) + '\t' +
            __esc(__HOLO_LN_META.name) + '\tfalse\t' + __esc(site) + '\tfalse\tnovel\n'
        );
    }
    if (word === 'popular' || word === 'latest') {
        var page = parseInt(sp[2] || '1', 10) || 1;
        return Promise.resolve(__plugin.popularNovels(page, {
            showLatestNovels: word === 'latest',
            filters: __defaultFilters()
        })).then(__formatFeed);
    }
    if (word === 'search') {
        var spage = parseInt(sp[2] || '1', 10) || 1;
        var query = tabParts[1] || '';
        return Promise.resolve(__plugin.searchNovels(query, spage)).then(__formatFeed);
    }
    if (word === 'details' || word === 'details2') {
        var dpath = (word === 'details2') ? (sp.slice(2).join(' ') || '') : (sp.slice(2).join(' ') || rest);
        return __getNovelCached(dpath).then(function(n) {
            var cover = __absUrl(__plugin.site || __HOLO_LN_META.site, n.cover || '');
            var genres = Array.isArray(n.genres) ? n.genres.join(', ') : String(n.genres || '');
            return 'OK\n' +
                'title\t' + __esc(n.name || '') + '\n' +
                'author\t' + __esc(n.author || '') + '\n' +
                'artist\t' + __esc(n.artist || '') + '\n' +
                'status\t' + __mapStatus(n.status) + '\n' +
                'genre\t' + __esc(genres) + '\n' +
                'thumbnail\t' + __esc(cover) + '\n' +
                'description\t' + __esc(n.summary || '') + '\n';
        });
    }
    if (word === 'chapters' || word === 'chapters2') {
        var cpath = sp.slice(2).join(' ');
        return __getNovelCached(cpath).then(function(n) {
            var baseChs = Array.isArray(n.chapters) ? n.chapters : [];
            if (baseChs.length > 0 || typeof __plugin.parsePage !== 'function') {
                return baseChs.slice();
            }
            // LNReader PagePlugin: chapters are fetched page-by-page via parsePage(path, String(page)).
            // Bound both page count and wall time so huge 50-volume novels (e.g. LNMTL) return cleanly
            // before the host ask timeout instead of timing out with 0 chapters.
            var total = Math.max(1, Math.min(20, parseInt(n.totalPages, 10) || 1));
            var startMs = holoHost.nowMs();
            var acc = [];
            var idx = 1;
            function nextPage() {
                if (idx > total || (acc.length > 0 && (holoHost.nowMs() - startMs) >= 9000)) {
                    n.chapters = acc;
                    return Promise.resolve(acc.slice());
                }
                var pageStr = String(idx++);
                return Promise.resolve(__plugin.parsePage(cpath, pageStr)).then(function(res) {
                    var part = (res && Array.isArray(res.chapters)) ? res.chapters : [];
                    if (part.length === 0) {
                        n.chapters = acc;
                        return acc.slice();
                    }
                    for (var pi = 0; pi < part.length; pi++) acc.push(part[pi]);
                    return nextPage();
                }, function(err) {
                    if (acc.length > 0) {
                        n.chapters = acc;
                        return acc.slice();
                    }
                    throw err;
                });
            }
            return nextPage();
        }).then(function(chs) {
            // LNReader v3.0.0 plugins return chapters oldest-first by default (often omitting chapterNumber).
            // Keep as-is only when explicitly descending; otherwise reverse to Holo Manga's newest-first order.
            function __chNum(c) {
                if (c && typeof c.chapterNumber === 'number' && isFinite(c.chapterNumber)) return c.chapterNumber;
                var m = /\b(?:chapter|ch\.?)\s*(\d+(?:\.\d+)?)/i.exec(String((c && c.name) || ''));
                return m ? parseFloat(m[1]) : -1;
            }
            if (chs.length >= 2) {
                var n0 = -1, nLast = -1;
                for (var fi = 0; fi < chs.length; fi++) {
                    var v = __chNum(chs[fi]);
                    if (v >= 0) { n0 = v; break; }
                }
                for (var li = chs.length - 1; li >= 0; li--) {
                    var v2 = __chNum(chs[li]);
                    if (v2 >= 0) { nLast = v2; break; }
                }
                if (!(n0 >= 0 && nLast >= 0 && n0 > nLast)) chs.reverse();
            }
            var out = 'OK\n';
            for (var i = 0; i < chs.length; i++) {
                var c = chs[i];
                if (!c || !c.path) continue;
                var num = (typeof c.chapterNumber === 'number') ? c.chapterNumber : (chs.length - i);
                out += __esc(c.path) + '\t' + __esc(c.name || ('Chapter ' + num)) + '\t' + num + '\t' + __parseReleaseMs(c.releaseTime) + '\t\n';
            }
            return out;
        });
    }
    if (word === 'chapter_html') {
        var chPath = sp.slice(2).join(' ');
        __lastHttpStatus = 0;
        __lastBodyBytes = null;
        return Promise.resolve(__plugin.parseChapter(chPath)).then(function(html) {
            var body = String(html || '');
            if (body.trim().length === 0) {
                if (__lastHttpStatus >= 400) {
                    return 'ERROR This chapter could not be loaded (HTTP ' + __lastHttpStatus + ').\n';
                }
                if (__lastBodyBytes && __lastBodyBytes.byteLength > 0 && __lastBodyBytes.byteLength < 16384) {
                    var hint = __utf8Decode(__lastBodyBytes);
                    if (/"locked"\s*:\s*true/i.test(hint)) {
                        return 'ERROR This chapter is locked on the site (early access or account required).\n';
                    }
                }
                return 'ERROR This chapter page is empty or unavailable on the site.\n';
            }
            return 'OK\n' + body;
        });
    }
    if (word === 'cover' || word === 'image' || word === 'image_info') {
        var url = sp.slice(2).join(' ');
        if (word === 'image' || word === 'image_info') {
            var imgFields = rawCmd.split('\t');
            url = '';
            for (var fi = imgFields.length - 1; fi >= 1; fi--) {
                if (imgFields[fi] && imgFields[fi].trim().length > 0) {
                    url = imgFields[fi].trim();
                    break;
                }
            }
            if (!url && sp.length > 2) url = sp.slice(2).join(' ').trim();
        }
        var abs = __absUrl(__plugin.site || __HOLO_LN_META.site, url);
        var siteRef = __plugin.site || __HOLO_LN_META.site || '';
        var out = 'OK\nurl\t' + __esc(abs) + '\n';
        var hasRef = false;
        if (__plugin.imageRequestInit && __plugin.imageRequestInit.headers) {
            var ih = __encodeHeaders(__plugin.imageRequestInit.headers);
            for (var hi = 0; hi < ih.length; hi++) {
                if (ih[hi][0].toLowerCase() === 'referer') hasRef = true;
                out += 'header\t' + __esc(ih[hi][0]) + '\t' + __esc(ih[hi][1]) + '\n';
            }
        }
        if (siteRef && !hasRef) out += 'header\tReferer\t' + __esc(siteRef) + '\n';
        if (word === 'image_info') out += 'intercept\t0\n';
        return Promise.resolve(out);
    }
    return Promise.resolve('ERROR unknown command\n');
}

globalThis.holoMain = function() {
    function pump() {
        var n = holoHost.nextCmd();
        if (n < 0) return;
        var cmd = holoHost.takeText(n);
        __handleCmd(cmd).then(function(res) {
            holoHost.result(res);
            pump();
        }).catch(function(err) {
            holoHost.result('ERROR ' + String(err && err.message ? err.message : err).replace(/[\r\n]/g, ' ') + '\n');
            pump();
        });
    }
    pump();
};
})();
"#;

#[cfg(all(test, feature = "quickjs"))]
mod tests {
    use super::*;
    use crate::instance::{Code, Instance, Prefs, Setup};
    use crate::js::{JsLimits, quickjs::QuickJsEngine};
    use crate::net::{Net, Request, Response};
    use std::sync::Arc;
    use std::time::Duration;

    struct MockLnNet;
    impl Net for MockLnNet {
        fn send(&self, req: &Request) -> Result<Response, String> {
            let body = if req.url.contains("/popular") {
                r#"<html><body>
                    <div class="novel"><a href="/novel/skyward">Skyward</a><img src="/covers/sky.jpg"/></div>
                </body></html>"#
            } else if req.url.contains("/search") {
                r#"<html><body>
                    <div class="novel"><a href="/novel/skyward">Skyward</a><img src="/covers/sky.jpg"/></div>
                </body></html>"#
            } else if req.url.contains("/novel/skyward") {
                r#"<html><body>
                    <h1>Skyward</h1>
                    <span class="author">B. Author</span>
                    <div class="summary">Up to the stars.</div>
                    <ul class="chapters">
                        <li><a href="/ch/1">Chapter 1</a></li>
                        <li><a href="/ch/2">Chapter 2</a></li>
                    </ul>
                </body></html>"#
            } else if req.url.contains("/ch/1") {
                r#"<html><body><div class="content"><p>Hello <em>LNReader</em>!</p></div></body></html>"#
            } else {
                ""
            };
            Ok(Response {
                status: 200,
                headers: vec![("content-type".into(), "text/html".into())],
                body: body.as_bytes().to_vec(),
                ..Default::default()
            })
        }
    }

    #[test]
    fn lnreader_v3_async_plugin_runs_end_to_end_in_quickjs() {
        let plugin = r#"
            const { fetchApi } = require("@libs/fetch");
            const { load } = require("cheerio");
            const { NovelStatus } = require("@libs/novelStatus");
            const { storage } = require("@libs/storage");
            const { Parser } = require("htmlparser2");

            class MockPlugin {
                constructor() {
                    this.id = "mockln";
                    this.name = "Mock LN";
                    this.site = "https://mockln.example/";
                    this.version = "1.0.0";
                }
                async popularNovels(page) {
                    storage.set("lastPage", page);
                    const res = await fetchApi(this.site + "popular?p=" + page);
                    const $ = load(await res.text());
                    const out = [];
                    $(".novel").each(function() {
                        const a = $(this).find("a");
                        const img = $(this).find("img");
                        out.push({ name: a.text().trim(), path: a.attr("href"), cover: img.attr("src") });
                    });
                    return out;
                }
                async searchNovels(q) {
                    const res = await fetchApi(this.site + "search?q=" + encodeURIComponent(q));
                    const $ = load(await res.text());
                    return $(".novel").map(function() {
                        return { name: $(this).find("a").text().trim(), path: $(this).find("a").attr("href"), cover: $(this).find("img").attr("src") };
                    });
                }
                async parseNovel(path) {
                    const res = await fetchApi(this.site.replace(/\/$/, "") + path);
                    const $ = load(await res.text());
                    const chapters = [];
                    $(".chapters li a").each(function(i) {
                        chapters.push({ name: $(this).text().trim(), path: $(this).attr("href"), chapterNumber: i + 1 });
                    });
                    return {
                        path,
                        name: $("h1").text().trim(),
                        author: $(".author").text().trim(),
                        status: NovelStatus.Ongoing,
                        summary: $(".summary").text().trim(),
                        cover: "/covers/sky.jpg",
                        genres: "Sci-Fi, Fantasy",
                        chapters
                    };
                }
                async parseChapter(path) {
                    const res = await fetchApi(this.site.replace(/\/$/, "") + path);
                    const html = await res.text();
                    let captured = "";
                    const p = new Parser({
                        ontext(t) { captured += t; }
                    });
                    p.write(html);
                    p.end();
                    return captured.indexOf("LNReader") >= 0 ? load(html)(".content").html() : "";
                }
            }
            exports.default = new MockPlugin();
        "#;

        let wrapped = wrap_plugin_js(plugin, "mockln", "Mock LN", "en", "https://mockln.example/", 777);
        let inst = Instance::start(Setup {
            name: "mockln".into(),
            code: Arc::new(Code::Owned(wrapped.into_bytes())),
            limits: Default::default(),
            net: Arc::new(MockLnNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: None,
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();

        assert_eq!(inst.ask("version", Duration::from_secs(10)).unwrap().trim(), "3");
        let srcs = inst.ask("sources", Duration::from_secs(10)).unwrap();
        assert!(srcs.contains("777\ten\tMock LN\tfalse\thttps://mockln.example/\tfalse\tnovel"), "{srcs}");
        let pop = inst.ask("popular en 1", Duration::from_secs(10)).unwrap();
        assert!(pop.contains("hasNextPage\ttrue") && pop.contains("/novel/skyward\tSkyward\thttps://mockln.example/covers/sky.jpg"), "{pop}");
        let srch = inst.ask("search en 1\tsky", Duration::from_secs(10)).unwrap();
        assert!(srch.contains("Skyward"), "{srch}");
        let det = inst.ask("details en /novel/skyward", Duration::from_secs(10)).unwrap();
        assert!(det.contains("title\tSkyward") && det.contains("author\tB. Author") && det.contains("status\t1"), "{det}");
        let chs = inst.ask("chapters en /novel/skyward", Duration::from_secs(10)).unwrap();
        let ch_lines: Vec<&str> = chs.lines().collect();
        assert_eq!(ch_lines.len(), 2, "{chs}");
        assert!(ch_lines[0].starts_with("/ch/2\tChapter 2"), "should be reversed newest-first: {chs}");
        let html = inst.ask("chapter_html en /ch/1", Duration::from_secs(10)).unwrap();
        assert!(html.contains("<p>Hello <em>LNReader</em>!</p>"), "{html}");
        let cov = inst.ask("cover en /covers/sky.jpg", Duration::from_secs(10)).unwrap();
        assert!(cov.contains("url\thttps://mockln.example/covers/sky.jpg"), "{cov}");
    }

    #[test]
    fn lnreader_web_globals_plugin_error_dayjs_and_default_filters_work() {
        let plugin = r#"
            const { fetchApi } = require("@libs/fetch");
            const { load } = require("cheerio");
            const { FilterTypes } = require("@libs/filterInputs");
            const { checkResponse, PluginError, assertNoChallenge } = require("@libs/pluginError");
            const dayjsMod = require("dayjs");
            const dayjs = dayjsMod && dayjsMod.__esModule ? dayjsMod.default : dayjsMod.default;
            class ModernPlugin {
                constructor() {
                    this.id = "asura-mock";
                    this.name = "Asura Mock";
                    this.site = "https://mockln.example";
                    this.filters = {
                        sort: { type: FilterTypes.Picker, value: "popular", options: [] },
                        genres: { type: FilterTypes.CheckboxGroup, value: [], options: [] }
                    };
                }
                async popularNovels(page, { showLatestNovels, filters }) {
                    const p = new URLSearchParams({ sort: showLatestNovels ? "update" : filters.sort.value });
                    p.set("limit", "20");
                    const u = new URL("/popular?" + p.toString(), this.site);
                    const h = new Headers({ "X-Test": "1" });
                    const fd = new FormData();
                    fd.append("a", "b");
                    if (!u.searchParams.get("sort") || h.get("x-test") !== "1" || fd.get("a") !== "b") {
                        throw new Error("web globals failed");
                    }
                    const d = dayjs().subtract(2, "days").format("LL");
                    if (!d || d === "Invalid Date") throw new Error("dayjs failed: " + d);
                    const res = checkResponse(await fetchApi(u.toString(), { headers: h }));
                    const text = await res.text();
                    assertNoChallenge(text, u.toString(), res.url);
                    if (!PluginError.Cloudflare) throw new Error("PluginError missing");
                    const $ = load(text);
                    return $(".novel").map(function(_, el) {
                        const a = $(el).find("a");
                        return { name: a.text().trim(), path: a.attr("href"), cover: $(el).find("img").attr("src") };
                    }).toArray();
                }
                async parseNovel(path) {
                    return { path, name: "Skyward", chapters: [] };
                }
                async parseChapter() {
                    const $ = load("<p>Hello</p><script>bad()</script><p>World</p>");
                    $("script").remove();
                    return $("body").html() || "";
                }
            }
            exports.default = new ModernPlugin();
        "#;
        let wrapped = wrap_plugin_js(plugin, "asura-mock", "Asura Mock", "en", "https://mockln.example", 888);
        let inst = Instance::start(Setup {
            name: "asura-mock".into(),
            code: Arc::new(Code::Owned(wrapped.into_bytes())),
            limits: Default::default(),
            net: Arc::new(MockLnNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: None,
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();
        let pop = inst.ask("popular en 1", Duration::from_secs(10)).unwrap();
        assert!(pop.contains("Skyward"), "{pop}");
        let html = inst.ask("chapter_html en /ch/1", Duration::from_secs(10)).unwrap();
        assert!(html.contains("<p>Hello</p>") && html.contains("<p>World</p>") && !html.contains("bad()"), "{html}");
    }

    #[test]
    fn lnreader_chapters_without_chapter_number_reverse_to_newest_first() {
        let plugin = r#"
            class NoNumPlugin {
                constructor() {
                    this.id = "nonum";
                    this.name = "NoNum";
                    this.site = "https://nonum.example/";
                }
                async parseNovel(path) {
                    return {
                        path,
                        name: "Book",
                        chapters: [
                            { name: "Chapter 1 - Start", path: "ch/1" },
                            { name: "Chapter 2 - Next", path: "ch/2" },
                            { name: "Chapter 3 - End", path: "ch/3" }
                        ]
                    };
                }
            }
            exports.default = new NoNumPlugin();
        "#;
        let wrapped = wrap_plugin_js(plugin, "nonum", "NoNum", "en", "https://nonum.example/", 999);
        let inst = Instance::start(Setup {
            name: "nonum".into(),
            code: Arc::new(Code::Owned(wrapped.into_bytes())),
            limits: Default::default(),
            net: Arc::new(MockLnNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: None,
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();
        let chs = inst.ask("chapters en /book", Duration::from_secs(10)).unwrap();
        let lines: Vec<&str> = chs.lines().collect();
        assert_eq!(lines.len(), 3, "{chs}");
        assert!(lines[0].starts_with("ch/3\tChapter 3 - End\t3\t"), "{chs}");
        assert!(lines[2].starts_with("ch/1\tChapter 1 - Start\t1\t"), "{chs}");
    }

    #[test]
    fn empty_chapter_and_image_info_behave_properly() {
        struct StatusNet;
        impl Net for StatusNet {
            fn send(&self, req: &Request) -> Result<Response, String> {
                let status = if req.url.contains("/404") { 404 } else { 200 };
                Ok(Response { status, headers: Vec::new(), body: Vec::new(), ..Default::default() })
            }
        }
        let plugin = r#"
            const fetchLib = require('@libs/fetch');
            class EmptyAndImgPlugin {
                constructor() {
                    this.id = "emptyimg";
                    this.name = "EmptyImg";
                    this.site = "https://novel.example/";
                }
                async parseChapter(path) {
                    const r = await fetchLib.fetchApi("https://novel.example" + path);
                    await r.text();
                    return "";
                }
            }
            exports.default = new EmptyAndImgPlugin();
        "#;
        let wrapped = wrap_plugin_js(plugin, "emptyimg", "EmptyImg", "en", "https://novel.example/", 777);
        let inst = Instance::start(Setup {
            name: "emptyimg".into(),
            code: Arc::new(Code::Owned(wrapped.into_bytes())),
            limits: Default::default(),
            net: Arc::new(StatusNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: None,
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();
        let err_404 = inst.ask("chapter_html en /404", Duration::from_secs(10)).unwrap_err();
        assert!(err_404.contains("HTTP 404"), "unexpected 404 err: {err_404}");
        let err_empty = inst.ask("chapter_html en /empty", Duration::from_secs(10)).unwrap_err();
        assert!(err_empty.to_lowercase().contains("empty"), "unexpected empty err: {err_empty}");

        let img = inst
            .ask("image en 0\thttps://novel.example/ch/1\thttps://cdn.example/art.png", Duration::from_secs(10))
            .unwrap();
        assert!(img.contains("url\thttps://cdn.example/art.png"), "{img}");
        assert!(img.contains("header\tReferer\thttps://novel.example/"), "{img}");

        let img_info = inst
            .ask("image_info en 0\thttps://novel.example/ch/1\thttps://cdn.example/art.png", Duration::from_secs(10))
            .unwrap();
        assert!(img_info.contains("url\thttps://cdn.example/art.png"), "{img_info}");
        assert!(img_info.contains("header\tReferer\thttps://novel.example/"), "{img_info}");
        assert!(img_info.contains("intercept\t0"), "{img_info}");
    }

    #[test]
    fn cheerio_element_objects_methods_xml_mode_and_redirects_work() {
        struct RedirectBinNet;
        impl Net for RedirectBinNet {
            fn send(&self, req: &Request) -> Result<Response, String> {
                if req.url == "https://novel.example/old-list" {
                    return Ok(Response {
                        status: 302,
                        headers: vec![("Location".into(), "/new-list?m=1".into())],
                        body: Vec::new(),
                        ..Default::default()
                    });
                }
                if req.url == "https://novel.example/new-list?m=1" {
                    return Ok(Response {
                        status: 200,
                        headers: vec![("Content-Type".into(), "text/html".into())],
                        body: br#"<html><body><div class="entry"><h2>Vol 1</h2><a href="/ch/1" data-k="v1">Ch 1</a><span class="keep"><b>bold</b></span><p>alpha<span>mid</span>omega</p></div></body></html>"#.to_vec(),
                        ..Default::default()
                    });
                }
                if req.url == "https://novel.example/bin" {
                    return Ok(Response {
                        status: 200,
                        headers: vec![("Content-Type".into(), "application/octet-stream".into())],
                        body: vec![0x50, 0x4b, 0x03, 0x04, 0xff, 0xfe, 0x00, 0x80],
                        ..Default::default()
                    });
                }
                if req.url == "https://novel.example/locked" {
                    return Ok(Response {
                        status: 200,
                        headers: vec![("Content-Type".into(), "application/json".into())],
                        body: br#"{"body":"","locked":true,"lock_reason":"early_access"}"#.to_vec(),
                        ..Default::default()
                    });
                }
                Ok(Response { status: 404, headers: Vec::new(), body: Vec::new(), ..Default::default() })
            }
        }

        let plugin = r#"
            const { fetchApi } = require('@libs/fetch');
            const { load } = require('cheerio');
            class CompatPlugin {
                constructor() {
                    this.id = "compat";
                    this.name = "Compat";
                    this.site = "https://novel.example";
                }
                async popularNovels() {
                    const res = await fetchApi("https://novel.example/old-list");
                    if (!res.ok || !res.redirected || res.url !== "https://novel.example/new-list?m=1") {
                        throw new Error("redirect failed: " + res.status + " " + res.url);
                    }
                    const html = await res.text();
                    const $ = load(html);
                    // 1) Element properties (CClaw + Madara pattern)
                    const tags = [];
                    $(".entry").find("h2, a").each((_, el) => {
                        tags.push(el.tagName + ":" + el.name + ":" + el.nodeType);
                        if (el.tagName === "a") {
                            if (el.attribs.href !== "/ch/1" || el.attribs["data-k"] !== "v1") {
                                throw new Error("attribs mismatch: " + JSON.stringify(el.attribs));
                            }
                            if ($(el).prop("tagName") !== "A") throw new Error("prop tagName not upper");
                        }
                    });
                    if (tags.join(",") !== "h2:h2:1,a:a:1") throw new Error("tags: " + tags.join(","));
                    // 2) Canonical identity for Set(toArray()).has(el) (Skythewood pattern)
                    const links = new Set($(".entry a").toArray());
                    let matched = 0;
                    $(".entry").find("*").each((_, el) => { if (links.has(el)) matched++; });
                    if (matched !== 1) throw new Error("Set identity broken: " + matched);
                    // 3) .has(), .end(), .addBack(), .contents() text nodes
                    if ($(".entry span").has("b").length !== 1) throw new Error("has() broken");
                    if ($(".entry").find("h2").end().hasClass("entry") !== true) throw new Error("end() broken");
                    if ($(".entry").find("h2").addBack().length !== 2) throw new Error("addBack() broken");
                    const texts = $(".entry p").contents().filter((_, n) => n.nodeType === 3).map((_, n) => $(n).text()).get();
                    if (texts.join("|") !== "alpha|omega") throw new Error("contents() text nodes: " + texts.join("|"));
                    // 4) xmlMode self-closing tags (Bunkobon OPF pattern)
                    const $x = load('<package><manifest><item id="a" href="1.xhtml"/><item id="b" href="2.xhtml"/></manifest></package>', { xmlMode: true });
                    if ($x("manifest > item").length !== 2) throw new Error("xmlMode items: " + $x("manifest > item").length);
                    // 5) Lossless binary arrayBuffer
                    const binRes = await fetchApi("https://novel.example/bin");
                    const bytes = new Uint8Array(await binRes.arrayBuffer());
                    if (bytes.length !== 8 || bytes[0] !== 0x50 || bytes[4] !== 0xff || bytes[6] !== 0x00 || bytes[7] !== 0x80) {
                        throw new Error("binary bytes corrupted: " + Array.from(bytes).join(","));
                    }
                    return [{ name: "Compat OK", path: "/ok", cover: "" }];
                }
                async parseChapter(path) {
                    const res = await fetchApi("https://novel.example" + path);
                    const j = await res.json();
                    return j.body || "";
                }
            }
            exports.default = new CompatPlugin();
        "#;

        let wrapped = wrap_plugin_js(plugin, "compat", "Compat", "en", "https://novel.example", 555);
        // Verify refresh_wrapped_js skips current shim and upgrades legacy shim.
        assert!(refresh_wrapped_js(wrapped.as_bytes()).is_none());
        let old_wrapped = format!(
            "// OLD SHIM\nvar __HOLO_LN_META = {{\"id\":\"compat\",\"name\":\"Compat\",\"lang\":\"en\",\"site\":\"https://novel.example\",\"sourceId\":555}};\n(function(module, exports, require) {{\n{plugin}\n}})(__holoLnModule, __holoLnModule.exports, __holoLnRequire);\n// OLD TAIL\n"
        );
        let refreshed = refresh_wrapped_js(old_wrapped.as_bytes()).expect("should refresh old shim");
        assert!(refresh_wrapped_js(&refreshed).is_none());

        let inst = Instance::start(Setup {
            name: "compat".into(),
            code: Arc::new(Code::Owned(refreshed)),
            limits: Default::default(),
            net: Arc::new(RedirectBinNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: None,
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();

        let pop = inst.ask("popular en 1", Duration::from_secs(10)).unwrap();
        assert!(pop.contains("Compat OK"), "{pop}");
        let locked_err = inst.ask("chapter_html en /locked", Duration::from_secs(10)).unwrap_err();
        assert!(locked_err.contains("locked"), "unexpected locked err: {locked_err}");
    }

    #[test]
    fn settimeout_binary_post_paginated_chapters_and_script_text_work() {
        struct ProtoPageNet;
        impl Net for ProtoPageNet {
            fn send(&self, req: &Request) -> Result<Response, String> {
                if req.url == "https://proto.example/grpc" {
                    assert_eq!(req.method, "POST");
                    assert_eq!(req.body, vec![0x00, 0x00, 0x00, 0x00, 0x03, 0x0a, 0x01, 0xff]);
                    return Ok(Response {
                        status: 200,
                        headers: vec![("Content-Type".into(), "application/grpc-web+proto".into())],
                        body: vec![0x00, 0x00, 0x00, 0x00, 0x02, 0x4f, 0x4b],
                        ..Default::default()
                    });
                }
                Ok(Response { status: 200, headers: Vec::new(), body: Vec::new(), ..Default::default() })
            }
        }

        let plugin = r#"
            const { fetchApi } = require('@libs/fetch');
            const { Parser } = require('htmlparser2');
            class ProtoPagePlugin {
                constructor() {
                    this.id = "protopage";
                    this.name = "ProtoPage";
                    this.site = "https://proto.example";
                }
                async parseNovel(path) {
                    // 1) Verify setTimeout resolves even after HOLO_COMPAT_SHIM ran
                    await new Promise(r => setTimeout(r, 50));
                    // 2) Verify AbortController timer is cancelled by finally before firing
                    const ac = new AbortController();
                    const t = setTimeout(() => ac.abort("timed out"), 4000);
                    try {
                        const payload = new Uint8Array([0x00, 0x00, 0x00, 0x00, 0x03, 0x0a, 0x01, 0xff]);
                        const res = await fetchApi("https://proto.example/grpc", { method: "POST", body: payload });
                        const buf = new Uint8Array(await res.arrayBuffer());
                        if (buf.length !== 7 || buf[5] !== 0x4f || buf[6] !== 0x4b) {
                            throw new Error("grpc resp mismatch");
                        }
                    } finally {
                        clearTimeout(t);
                    }
                    if (ac.signal.aborted) throw new Error("clearTimeout race failed");
                    // 3) Verify htmlparser2 emits <script> raw text (LNMTL pattern)
                    let scriptText = "";
                    let inScript = false;
                    const p = new Parser({
                        onopentag(n) { if (n === "script") inScript = true; },
                        ontext(tx) { if (inScript) scriptText += tx; },
                        onclosetag(n) { if (n === "script") inScript = false; }
                    });
                    p.write('<main></main><script>var vols = [{"id":1},{"id":2}]; if (a < b) {}</script>');
                    p.end();
                    if (!scriptText.includes('[{"id":1},{"id":2}]') || !scriptText.includes('a < b')) {
                        throw new Error("script text missing: " + scriptText);
                    }
                    return { path, name: "Paged Novel", totalPages: 2, chapters: [] };
                }
                async parsePage(path, page) {
                    const p = Number(page);
                    return {
                        chapters: [
                            { name: "Chapter " + (p * 2 - 1), path: "/ch/" + (p * 2 - 1), chapterNumber: p * 2 - 1 },
                            { name: "Chapter " + (p * 2), path: "/ch/" + (p * 2), chapterNumber: p * 2 }
                        ]
                    };
                }
            }
            exports.default = new ProtoPagePlugin();
        "#;

        let wrapped = wrap_plugin_js(plugin, "protopage", "ProtoPage", "en", "https://proto.example", 666);
        let inst = Instance::start(Setup {
            name: "protopage".into(),
            code: Arc::new(Code::Owned(wrapped.into_bytes())),
            limits: Default::default(),
            net: Arc::new(ProtoPageNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: None,
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();

        let chs = inst.ask("chapters en /book", Duration::from_secs(10)).unwrap();
        let lines: Vec<&str> = chs.lines().collect();
        assert_eq!(lines.len(), 4, "expected 4 paginated chapters, got: {chs}");
        assert!(lines[0].starts_with("/ch/4\tChapter 4\t4\t"), "{chs}");
        assert!(lines[3].starts_with("/ch/1\tChapter 1\t1\t"), "{chs}");
    }

    #[test]
    #[ignore = "live network test against LNReader v3.0.0 repository"]
    fn live_lnreader_repo_install_and_browse_real_plugins() {
        let repo_url = "https://raw.githubusercontent.com/LNReader/lnreader-plugins/plugins/v3.0.0/.dist/plugins.min.json";
        let entries = crate::index::fetch(repo_url).unwrap().expect("LNReader manifest");
        eprintln!("Parsed {} LNReader entries", entries.len());
        assert!(entries.len() > 300);

        let dir = std::env::temp_dir().join(format!("holo-ln-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let net = Arc::new(crate::net::Web::default());
        let engine = crate::engine::Engine::new(dir.clone(), net, Default::default())
            .with_js_module(Arc::new(QuickJsEngine));
        engine.remember(repo_url, &entries);

        for target_id in ["allnovel", "asurascans", "novelbin", "royalroad", "daonovel"] {
            let pkg = format!("lnreader.{target_id}");
            let entry = entries.iter().find(|e| e.pkg == pkg).unwrap_or_else(|| panic!("missing {pkg}"));
            let desc = engine.install(&entry.module, &entry.pkg)
                .unwrap_or_else(|err| panic!("install {pkg} ({}) failed: {err}", entry.module));
            eprintln!("INSTALLED {pkg}: {} sources (sid={})", desc.sources.len(), desc.sources[0].id);
            let sid = desc.sources[0].id;
            if matches!(target_id, "asurascans" | "allnovel" | "novelbin") {
                match engine.feed(sid, crate::engine::Feed::Popular, 1) {
                    Ok((items, _more)) => {
                        eprintln!("  popular({target_id}): {} items; first={:?}", items.len(), items.first().map(|i| (&i.title, &i.url)));
                        assert!(!items.is_empty(), "{target_id} popular returned 0 items");
                        let first = &items[0];
                        let det = engine.details(sid, &first.url).unwrap_or_else(|e| panic!("{target_id} details failed: {e}"));
                        eprintln!("  details({target_id}): title={:?} author={:?} desc_len={}", det.title, det.author, det.description.len());
                        let chs = engine.chapters(sid, &first.url).unwrap_or_else(|e| panic!("{target_id} chapters failed: {e}"));
                        eprintln!("  chapters({target_id}): {} chapters; first={:?}", chs.len(), chs.last().map(|c| (&c.name, &c.url)));
                        if let Some(ch) = chs.last() {
                            match engine.chapter_html(sid, &ch.url) {
                                Ok(html) => eprintln!("  chapter_html({target_id}): {} bytes", html.len()),
                                Err(e) => eprintln!("  chapter_html({target_id}) err (may be locked): {e}"),
                            }
                        }
                    }
                    Err(e) => eprintln!("  popular({target_id}) err: {e}"),
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
