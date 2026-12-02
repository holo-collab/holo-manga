package android.os;

import java.util.Locale;

public final class LocaleList {
    private final Locale[] list;
    private LocaleList(Locale... l) { list = l; }
    public static LocaleList getDefault() { return new LocaleList(Locale.getDefault()); }
    public static LocaleList getAdjustedDefault() { return getDefault(); }
    public Locale get(int i) { return list[i]; }
    public int size() { return list.length; }
    public boolean isEmpty() { return list.length == 0; }
}
