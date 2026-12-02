package android.text;

public interface Spanned extends CharSequence {
    int SPAN_MARK_MARK = 0x11, SPAN_MARK_POINT = 0x12, SPAN_POINT_MARK = 0x21, SPAN_POINT_POINT = 0x22,
        SPAN_EXCLUSIVE_EXCLUSIVE = 0x21, SPAN_INCLUSIVE_EXCLUSIVE = 0x11, SPAN_EXCLUSIVE_INCLUSIVE = 0x22, SPAN_INCLUSIVE_INCLUSIVE = 0x12;
    <T> T[] getSpans(int start, int end, Class<T> type);
    int getSpanStart(Object span);
    int getSpanEnd(Object span);
    int getSpanFlags(Object span);
    int nextSpanTransition(int start, int limit, Class type);
}
