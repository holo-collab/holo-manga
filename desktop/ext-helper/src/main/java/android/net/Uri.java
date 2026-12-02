package android.net;

import java.net.URLDecoder;
import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** Android's address object, read with Java's parser. Unparseable text keeps its string form. */
public class Uri implements Comparable<Uri> {
    public static final Uri EMPTY = new Uri("");
    private final String text;
    private final java.net.URI parsed;

    private Uri(String text) {
        this.text = text;
        java.net.URI p = null;
        try { p = new java.net.URI(text); } catch (Exception ignored) {}
        parsed = p;
    }

    public static Uri parse(String s) { return new Uri(s); }
    public static Uri fromFile(java.io.File f) { return new Uri(f.toURI().toString()); }
    public static String encode(String s) { return encode(s, null); }
    public static String encode(String s, String allow) {
        if (s == null) return null;
        StringBuilder out = new StringBuilder();
        for (char c : s.toCharArray()) {
            if (Character.isLetterOrDigit(c) && c < 128 || "_-!.~'()*".indexOf(c) >= 0 || (allow != null && allow.indexOf(c) >= 0)) out.append(c);
            else out.append(URLEncoder.encode(String.valueOf(c), StandardCharsets.UTF_8).replace("+", "%20"));
        }
        return out.toString();
    }
    public static String decode(String s) { return s == null ? null : URLDecoder.decode(s.replace("+", "%2B"), StandardCharsets.UTF_8); }

    public String getScheme() { return parsed == null ? null : parsed.getScheme(); }
    public String getHost() { return parsed == null ? null : parsed.getHost(); }
    public int getPort() { return parsed == null ? -1 : parsed.getPort(); }
    public String getAuthority() { return parsed == null ? null : parsed.getAuthority(); }
    public String getPath() { return parsed == null ? null : parsed.getPath(); }
    public String getEncodedPath() { return parsed == null ? null : parsed.getRawPath(); }
    public String getQuery() { return parsed == null ? null : parsed.getQuery(); }
    public String getEncodedQuery() { return parsed == null ? null : parsed.getRawQuery(); }
    public String getFragment() { return parsed == null ? null : parsed.getFragment(); }
    public boolean isAbsolute() { return getScheme() != null; }
    public boolean isRelative() { return !isAbsolute(); }

    public List<String> getPathSegments() {
        String p = getPath();
        List<String> out = new ArrayList<>();
        if (p == null) return out;
        for (String s : p.split("/")) if (!s.isEmpty()) out.add(s);
        return out;
    }
    public String getLastPathSegment() {
        List<String> s = getPathSegments();
        return s.isEmpty() ? null : s.get(s.size() - 1);
    }
    public String getQueryParameter(String key) {
        List<String> all = getQueryParameters(key);
        return all.isEmpty() ? null : all.get(0);
    }
    public List<String> getQueryParameters(String key) {
        List<String> out = new ArrayList<>();
        String q = getEncodedQuery();
        if (q == null) return out;
        for (String part : q.split("&")) {
            int eq = part.indexOf('=');
            String k = decode(eq < 0 ? part : part.substring(0, eq));
            if (k.equals(key)) out.add(eq < 0 ? "" : URLDecoder.decode(part.substring(eq + 1), StandardCharsets.UTF_8));
        }
        return out;
    }
    public java.util.Set<String> getQueryParameterNames() {
        java.util.Set<String> out = new java.util.LinkedHashSet<>();
        String q = getEncodedQuery();
        if (q == null) return out;
        for (String part : q.split("&")) {
            int eq = part.indexOf('=');
            out.add(decode(eq < 0 ? part : part.substring(0, eq)));
        }
        return out;
    }

    public Builder buildUpon() { return new Builder(this); }
    @Override public String toString() { return text; }
    @Override public boolean equals(Object o) { return o instanceof Uri && ((Uri) o).text.equals(text); }
    @Override public int hashCode() { return text.hashCode(); }
    @Override public int compareTo(Uri o) { return text.compareTo(o.text); }

    public static final class Builder {
        private String scheme, authority, path = "", fragment;
        private final StringBuilder query = new StringBuilder();
        public Builder() {}
        Builder(Uri u) {
            scheme = u.getScheme();
            authority = u.parsed == null ? null : u.parsed.getRawAuthority();
            path = u.getEncodedPath() == null ? "" : u.getEncodedPath();
            if (u.getEncodedQuery() != null) query.append(u.getEncodedQuery());
            fragment = u.parsed == null ? null : u.parsed.getRawFragment();
        }
        public Builder scheme(String s) { scheme = s; return this; }
        public Builder authority(String a) { authority = a; return this; }
        public Builder encodedAuthority(String a) { authority = a; return this; }
        public Builder path(String p) { path = p == null ? "" : encode(p, "/"); return this; }
        public Builder encodedPath(String p) { path = p == null ? "" : p; return this; }
        public Builder appendPath(String seg) { return appendEncodedPath(encode(seg)); }
        public Builder appendEncodedPath(String seg) {
            if (!path.endsWith("/")) path += "/";
            path += seg.startsWith("/") ? seg.substring(1) : seg;
            return this;
        }
        public Builder appendQueryParameter(String k, String v) {
            if (query.length() > 0) query.append('&');
            query.append(encode(k)).append('=').append(encode(v));
            return this;
        }
        public Builder clearQuery() { query.setLength(0); return this; }
        public Builder encodedQuery(String q) { query.setLength(0); if (q != null) query.append(q); return this; }
        public Builder query(String q) { return encodedQuery(q == null ? null : encode(q, "=&")); }
        public Builder fragment(String f) { fragment = f == null ? null : encode(f); return this; }
        public Builder encodedFragment(String f) { fragment = f; return this; }
        public Uri build() {
            StringBuilder sb = new StringBuilder();
            if (scheme != null) sb.append(scheme).append(':');
            if (authority != null) sb.append("//").append(authority);
            if (authority != null && !path.isEmpty() && !path.startsWith("/")) sb.append('/');
            sb.append(path);
            if (query.length() > 0) sb.append('?').append(query);
            if (fragment != null) sb.append('#').append(fragment);
            return new Uri(sb.toString());
        }
        @Override public String toString() { return build().toString(); }
    }
}
