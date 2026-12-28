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

const LNREADER_SHIM_HEAD: &str = r#"
(function() {
var __holoLnModule = { exports: {} };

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

function __parseHttpResp(raw) {
    if (!raw) return { status: 0, statusText: 'No response', headers: {}, body: '' };
    var pos = 0;
    function line() {
        var nl = raw.indexOf('\n', pos);
        if (nl < 0) return null;
        var s = raw.slice(pos, nl);
        pos = nl + 1;
        return s;
    }
    var statusStr = line();
    if (statusStr === null) return { status: 0, statusText: raw, headers: {}, body: '' };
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
    var body = raw.slice(pos);
    return { status: status, statusText: reason || String(status), headers: headers, body: body };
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

function __fetchApi(url, init) {
    try {
        var opts = init || {};
        var method = String(opts.method || 'GET').toUpperCase();
        var headers = __encodeHeaders(opts.headers);
        var bodyStr = '';
        if (opts.body !== undefined && opts.body !== null) {
            bodyStr = (typeof opts.body === 'string') ? opts.body : String(opts.body);
        }
        var lines = [method, String(url), String(headers.length)];
        for (var i = 0; i < headers.length; i++) {
            lines.push(headers[i][0].replace(/[\r\n]/g, ''));
            lines.push(headers[i][1].replace(/[\r\n]/g, ''));
        }
        // byte length of UTF-8 body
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
        var rlen = holoHost.http(req);
        if (rlen < 0) return Promise.reject(new Error('HTTP request failed'));
        var raw = holoHost.takeText(rlen);
        var parsed = __parseHttpResp(raw);
        var ok = parsed.status >= 200 && parsed.status < 300;
        var respObj = {
            ok: ok,
            status: parsed.status,
            statusText: parsed.statusText,
            url: String(url),
            headers: __makeHeaders(parsed.headers),
            text: function() { return Promise.resolve(parsed.body); },
            json: function() {
                try { return Promise.resolve(JSON.parse(parsed.body)); }
                catch (e) { return Promise.reject(e); }
            },
            clone: function() { return respObj; }
        };
        return Promise.resolve(respObj);
    } catch (e) {
        return Promise.reject(e);
    }
}

function __fetchText(url, init) {
    return __fetchApi(url, init).then(function(r) { return r.text(); });
}

// --- Native Rust HTML5/CSS cheerio shim via holoHost.html* ---
// Op codes mirror crates/ext-js/src/html.rs
var HI_SELECT_FIRST = 0, HI_PARENT = 1, HI_NEXT_ELEM_SIB = 2, HI_PREV_ELEM_SIB = 3,
    HI_BODY = 4, HI_CLOSEST = 9, HI_HAS_CLASS = 12, HI_IS_SELECTOR = 14, HI_REMOVE = 17, HI_EMPTY = 18;
var HL_SELECT = 0, HL_CHILDREN = 1, HL_PARENTS = 2, HL_SIBLING_ELEMS = 5;
var HS_ATTR = 0, HS_TEXT = 2, HS_INNER_HTML = 7, HS_OUTER_HTML = 8, HS_TAG_NAME = 9,
    HS_VAL = 13, HS_SET_ATTR = 17, HS_SET_TEXT = 18, HS_SET_HTML = 19;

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

function __cheerioLoad(html) {
    var doc = holoHost.htmlParse(String(html || ''), 0, -1, __HOLO_LN_META.site || '', 0);
    var root = holoHost.htmlInt(doc, 0, HI_BODY, '');
    if (root < 0) root = 0;

    function wrap(ids) {
        var uniq = [];
        var seen = {};
        for (var i = 0; i < ids.length; i++) {
            var id = ids[i];
            if (typeof id === 'number' && id >= 0 && !seen[id]) {
                seen[id] = true;
                uniq.push(id);
            }
        }
        var obj = {
            _ids: uniq,
            length: uniq.length
        };
        for (var j = 0; j < uniq.length; j++) obj[j] = uniq[j];

        obj.find = function(sel) {
            var out = [];
            for (var k = 0; k < uniq.length; k++) {
                var sub = __htmlIds(doc, uniq[k], HL_SELECT, String(sel));
                for (var m = 0; m < sub.length; m++) out.push(sub[m]);
            }
            return wrap(out);
        };
        obj.text = function(val) {
            if (val !== undefined) {
                for (var k = 0; k < uniq.length; k++) __htmlStr(doc, uniq[k], HS_SET_TEXT, String(val), '');
                return obj;
            }
            var parts = [];
            for (var k = 0; k < uniq.length; k++) {
                var t = __htmlStr(doc, uniq[k], HS_TEXT, '', '');
                if (t) parts.push(t);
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
            if (v !== undefined) {
                for (var i = 0; i < uniq.length; i++) __htmlStr(doc, uniq[i], HS_SET_ATTR, String(k), String(v));
                return obj;
            }
            if (uniq.length === 0) return undefined;
            var val = __htmlStr(doc, uniq[0], HS_ATTR, String(k), '');
            return (val === undefined || val === '') ? undefined : val;
        };
        obj.prop = obj.attr;
        obj.val = function() {
            if (uniq.length === 0) return undefined;
            return __htmlStr(doc, uniq[0], HS_VAL, '', '');
        };
        obj.each = function(fn) {
            for (var i = 0; i < uniq.length; i++) {
                if (fn.call(uniq[i], i, uniq[i]) === false) break;
            }
            return obj;
        };
        obj.map = function(fn) {
            var res = [];
            for (var i = 0; i < uniq.length; i++) {
                var v = fn.call(uniq[i], i, uniq[i]);
                if (v !== null && v !== undefined) res.push(v);
            }
            res.get = function() { return res; };
            res.toArray = function() { return res; };
            return res;
        };
        obj.get = function(i) {
            if (i === undefined) return uniq.slice();
            return i < 0 ? uniq[uniq.length + i] : uniq[i];
        };
        obj.toArray = function() { return uniq.slice(); };
        obj.first = function() { return wrap(uniq.length ? [uniq[0]] : []); };
        obj.last = function() { return wrap(uniq.length ? [uniq[uniq.length - 1]] : []); };
        obj.eq = function(i) {
            var idx = i < 0 ? uniq.length + i : i;
            return wrap((idx >= 0 && idx < uniq.length) ? [uniq[idx]] : []);
        };
        obj.children = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var cs = __htmlIds(doc, uniq[i], HL_CHILDREN, '');
                for (var c = 0; c < cs.length; c++) {
                    if (!sel || holoHost.htmlInt(doc, cs[c], HI_IS_SELECTOR, String(sel)) === 1) out.push(cs[c]);
                }
            }
            return wrap(out);
        };
        obj.parent = function() {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var p = holoHost.htmlInt(doc, uniq[i], HI_PARENT, '');
                if (p >= 0) out.push(p);
            }
            return wrap(out);
        };
        obj.parents = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var ps = __htmlIds(doc, uniq[i], HL_PARENTS, '');
                for (var p = 0; p < ps.length; p++) {
                    if (!sel || holoHost.htmlInt(doc, ps[p], HI_IS_SELECTOR, String(sel)) === 1) out.push(ps[p]);
                }
            }
            return wrap(out);
        };
        obj.next = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var n = holoHost.htmlInt(doc, uniq[i], HI_NEXT_ELEM_SIB, '');
                if (n >= 0 && (!sel || holoHost.htmlInt(doc, n, HI_IS_SELECTOR, String(sel)) === 1)) out.push(n);
            }
            return wrap(out);
        };
        obj.prev = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var n = holoHost.htmlInt(doc, uniq[i], HI_PREV_ELEM_SIB, '');
                if (n >= 0 && (!sel || holoHost.htmlInt(doc, n, HI_IS_SELECTOR, String(sel)) === 1)) out.push(n);
            }
            return wrap(out);
        };
        obj.siblings = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var ss = __htmlIds(doc, uniq[i], HL_SIBLING_ELEMS, '');
                for (var s = 0; s < ss.length; s++) {
                    if (!sel || holoHost.htmlInt(doc, ss[s], HI_IS_SELECTOR, String(sel)) === 1) out.push(ss[s]);
                }
            }
            return wrap(out);
        };
        obj.closest = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var c = holoHost.htmlInt(doc, uniq[i], HI_CLOSEST, String(sel));
                if (c >= 0) out.push(c);
            }
            return wrap(out);
        };
        obj.remove = function() {
            for (var i = 0; i < uniq.length; i++) holoHost.htmlInt(doc, uniq[i], HI_REMOVE, '');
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
            return uniq.length > 0 && holoHost.htmlInt(doc, uniq[0], HI_IS_SELECTOR, String(sel)) === 1;
        };
        obj.filter = function(selOrFn) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var keep = (typeof selOrFn === 'function')
                    ? !!selOrFn.call(uniq[i], i, uniq[i])
                    : holoHost.htmlInt(doc, uniq[i], HI_IS_SELECTOR, String(selOrFn)) === 1;
                if (keep) out.push(uniq[i]);
            }
            return wrap(out);
        };
        obj.not = function(sel) {
            var out = [];
            for (var i = 0; i < uniq.length; i++) {
                var skip = (typeof sel === 'function')
                    ? !!sel.call(uniq[i], i, uniq[i])
                    : holoHost.htmlInt(doc, uniq[i], HI_IS_SELECTOR, String(sel)) === 1;
                if (!skip) out.push(uniq[i]);
            }
            return wrap(out);
        };
        obj.contents = function() { return obj.children(); };
        return obj;
    }

    function $(sel, ctx) {
        if (sel === null || sel === undefined || sel === '') return wrap([]);
        if (typeof sel === 'number') return wrap([sel]);
        if (typeof sel === 'object' && sel._ids) return sel;
        if (typeof sel !== 'string') return wrap([]);
        var base = root;
        if (typeof ctx === 'number') base = ctx;
        else if (ctx && ctx._ids && ctx._ids.length) base = ctx._ids[0];
        return wrap(__htmlIds(doc, base, HL_SELECT, sel));
    }
    $.html = function(el) {
        if (el === undefined) return __htmlStr(doc, root, HS_INNER_HTML, '', '') || '';
        var id = (typeof el === 'number') ? el : (el && el._ids ? el._ids[0] : -1);
        return (id >= 0 ? __htmlStr(doc, id, HS_OUTER_HTML, '', '') : '') || '';
    };
    $.root = function() { return wrap([root]); };
    $.text = function() { return __htmlStr(doc, root, HS_TEXT, '', '') || ''; };
    $.load = __cheerioLoad;
    return $;
}

// --- Lightweight htmlparser2 streaming Parser ---
function __HtmlParser2(handlers) {
    this._h = handlers || {};
    this._buf = '';
}
__HtmlParser2.prototype.write = function(chunk) {
    this._buf += String(chunk || '');
};
__HtmlParser2.prototype.end = function() {
    var s = this._buf, h = this._h, i = 0, len = s.length, textStart = 0;
    var skipTag = '';
    while (i < len) {
        var lt = s.indexOf('<', i);
        if (lt < 0) break;
        if (!skipTag && lt > textStart && h.ontext) h.ontext(__decodeEntities(s.slice(textStart, lt)));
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
            if (skipTag) {
                if (cname === skipTag) skipTag = '';
                continue;
            }
            if (h.onclosetag) h.onclosetag(cname);
            continue;
        }
        if (skipTag) continue;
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
        if (selfClose) {
            if (h.onclosetag) h.onclosetag(name);
        } else if (name === 'script' || name === 'style') {
            skipTag = name;
        }
    }
    if (!skipTag && textStart < len && h.ontext) h.ontext(__decodeEntities(s.slice(textStart)));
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

// --- Lightweight dayjs shim ---
function __dayjs(input) {
    var d = input === undefined ? new Date() : new Date(input);
    var ms = isNaN(d.getTime()) ? 0 : d.getTime();
    var obj = {
        valueOf: function() { return ms; },
        unix: function() { return Math.floor(ms / 1000); },
        isValid: function() { return !isNaN(d.getTime()); },
        toISOString: function() { return isNaN(d.getTime()) ? '' : d.toISOString(); },
        toDate: function() { return d; },
        subtract: function() { return obj; },
        add: function() { return obj; },
        format: function() { return isNaN(d.getTime()) ? '' : d.toISOString().slice(0, 10); }
    };
    return obj;
}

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
        NovelStatus: {
            Unknown: 'Unknown',
            Ongoing: 'Ongoing',
            Completed: 'Completed',
            Licensed: 'Licensed',
            PublishingFinished: 'Publishing Finished',
            Cancelled: 'Cancelled',
            OnHiatus: 'On Hiatus'
        }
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
    '@libs/storage': { storage: __lnStorage },
    '@libs/defaultCover': { defaultCover: '' },
    '@libs/isAbsoluteUrl': { isUrlAbsolute: function(u) { return /^https?:\/\//i.test(u || ''); } },
    'dayjs': __dayjs,
    'urlencode': function(s) { return encodeURIComponent(String(s || '')); }
};

function __holoLnRequire(mod) {
    if (Object.prototype.hasOwnProperty.call(__modules, mod)) return __modules[mod];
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

function __getNovelCached(path) {
    var now = holoHost.nowMs();
    if (__lastNovel.path === path && __lastNovel.data && (now - __lastNovel.at) < 30000) {
        return Promise.resolve(__lastNovel.data);
    }
    return Promise.resolve(__plugin.parseNovel(path)).then(function(data) {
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
            filters: {}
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
            var chs = Array.isArray(n.chapters) ? n.chapters.slice() : [];
            // Reverse ascending chapter lists to Holo Manga's newest-first convention.
            if (chs.length >= 2) {
                var n0 = (typeof chs[0].chapterNumber === 'number') ? chs[0].chapterNumber : -1;
                var nLast = (typeof chs[chs.length - 1].chapterNumber === 'number') ? chs[chs.length - 1].chapterNumber : -1;
                if (n0 >= 0 && nLast > n0) chs.reverse();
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
        return Promise.resolve(__plugin.parseChapter(chPath)).then(function(html) {
            return 'OK\n' + String(html || '');
        });
    }
    if (word === 'cover') {
        var url = sp.slice(2).join(' ');
        var abs = __absUrl(__plugin.site || __HOLO_LN_META.site, url);
        var siteRef = __plugin.site || __HOLO_LN_META.site || '';
        var out = 'OK\nurl\t' + __esc(abs) + '\n';
        if (siteRef) out += 'header\tReferer\t' + __esc(siteRef) + '\n';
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
}
