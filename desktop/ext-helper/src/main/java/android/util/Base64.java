package android.util;

/** Android's Base64 on top of Java's. */
public final class Base64 {
    public static final int DEFAULT = 0, NO_PADDING = 1, NO_WRAP = 2, CRLF = 4, URL_SAFE = 8, NO_CLOSE = 16;

    private static java.util.Base64.Encoder encoder(int flags) {
        java.util.Base64.Encoder e = (flags & URL_SAFE) != 0 ? java.util.Base64.getUrlEncoder()
            : (flags & NO_WRAP) != 0 ? java.util.Base64.getEncoder() : java.util.Base64.getMimeEncoder(76, new byte[]{'\n'});
        return (flags & NO_PADDING) != 0 ? e.withoutPadding() : e;
    }

    public static byte[] encode(byte[] input, int flags) {
        byte[] out = encoder(flags).encode(input);
        if ((flags & NO_WRAP) == 0 && out.length > 0) {
            byte[] withEnd = java.util.Arrays.copyOf(out, out.length + 1);
            withEnd[out.length] = '\n';
            return withEnd;
        }
        return out;
    }
    public static byte[] encode(byte[] input, int offset, int len, int flags) {
        return encode(java.util.Arrays.copyOfRange(input, offset, offset + len), flags);
    }
    public static String encodeToString(byte[] input, int flags) {
        return new String(encode(input, flags), java.nio.charset.StandardCharsets.US_ASCII);
    }
    public static String encodeToString(byte[] input, int offset, int len, int flags) {
        return new String(encode(input, offset, len, flags), java.nio.charset.StandardCharsets.US_ASCII);
    }
    public static byte[] decode(String s, int flags) { return decode(s.getBytes(java.nio.charset.StandardCharsets.US_ASCII), flags); }
    public static byte[] decode(byte[] input, int flags) {
        // Android ignores line breaks and spaces, and takes both alphabets.
        StringBuilder sb = new StringBuilder(input.length);
        for (byte b : input) {
            char c = (char) b;
            if (c == '-') c = '+';
            else if (c == '_') c = '/';
            if (!Character.isWhitespace(c)) sb.append(c);
        }
        String s = sb.toString();
        int pad = s.indexOf('=');
        if (pad >= 0) s = s.substring(0, pad);
        switch (s.length() % 4) {
            case 1: s = s.substring(0, s.length() - 1); break;
            case 2: s += "=="; break;
            case 3: s += "="; break;
            default: break;
        }
        return java.util.Base64.getDecoder().decode(s);
    }
}
