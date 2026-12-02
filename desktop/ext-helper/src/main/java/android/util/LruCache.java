package android.util;

import java.util.LinkedHashMap;
import java.util.Map;

/** Android's size-limited cache: when full, drops the entries used least recently. */
public class LruCache<K, V> {
    private final LinkedHashMap<K, V> map = new LinkedHashMap<>(0, 0.75f, true);
    private int size, maxSize, putCount, createCount, evictionCount, hitCount, missCount;

    public LruCache(int maxSize) {
        if (maxSize <= 0) throw new IllegalArgumentException("maxSize <= 0");
        this.maxSize = maxSize;
    }

    public final V get(K key) {
        if (key == null) throw new NullPointerException("key == null");
        synchronized (this) {
            V v = map.get(key);
            if (v != null) { hitCount++; return v; }
            missCount++;
        }
        V made = create(key);
        if (made == null) return null;
        V old;
        synchronized (this) {
            createCount++;
            old = map.put(key, made);
            if (old != null) map.put(key, old); // someone else put one meanwhile: keep theirs
            else size += safeSizeOf(key, made);
        }
        if (old != null) { entryRemoved(false, key, made, old); return old; }
        trimToSize(maxSize);
        return made;
    }

    public final V put(K key, V value) {
        if (key == null || value == null) throw new NullPointerException("key == null || value == null");
        V old;
        synchronized (this) {
            putCount++;
            size += safeSizeOf(key, value);
            old = map.put(key, value);
            if (old != null) size -= safeSizeOf(key, old);
        }
        if (old != null) entryRemoved(false, key, old, value);
        trimToSize(maxSize);
        return old;
    }

    public void trimToSize(int max) {
        while (true) {
            K key;
            V value;
            synchronized (this) {
                if (size <= max || map.isEmpty()) break;
                Map.Entry<K, V> eldest = map.entrySet().iterator().next();
                key = eldest.getKey();
                value = eldest.getValue();
                map.remove(key);
                size -= safeSizeOf(key, value);
                evictionCount++;
            }
            entryRemoved(true, key, value, null);
        }
    }

    public final V remove(K key) {
        if (key == null) throw new NullPointerException("key == null");
        V old;
        synchronized (this) {
            old = map.remove(key);
            if (old != null) size -= safeSizeOf(key, old);
        }
        if (old != null) entryRemoved(false, key, old, null);
        return old;
    }

    public void resize(int maxSize) {
        if (maxSize <= 0) throw new IllegalArgumentException("maxSize <= 0");
        synchronized (this) { this.maxSize = maxSize; }
        trimToSize(maxSize);
    }

    protected void entryRemoved(boolean evicted, K key, V oldValue, V newValue) {}
    protected V create(K key) { return null; }
    protected int sizeOf(K key, V value) { return 1; }

    private int safeSizeOf(K key, V value) {
        int n = sizeOf(key, value);
        if (n < 0) throw new IllegalStateException("Negative size: " + key + "=" + value);
        return n;
    }

    public final void evictAll() { trimToSize(-1); }
    public synchronized final int size() { return size; }
    public synchronized final int maxSize() { return maxSize; }
    public synchronized final int hitCount() { return hitCount; }
    public synchronized final int missCount() { return missCount; }
    public synchronized final int createCount() { return createCount; }
    public synchronized final int putCount() { return putCount; }
    public synchronized final int evictionCount() { return evictionCount; }
    public synchronized final Map<K, V> snapshot() { return new LinkedHashMap<>(map); }
}
