package com.paradox.text;

/**
 * Render-thread cache of prepared strings: {@link TextGeometry} by what changes the quads (code
 * points, styles, base colour, background, shadow), independent of position.
 *
 * <p>An open-addressing table on a 64-bit key: a lookup is a few array reads and no allocation.
 * Each entry also keeps the fields the key was mixed from and is checked against them, so two
 * strings can only meet on a full 64-bit collision of the same length, colour and background.
 *
 * <p>Strings vanilla has to draw (a {@code ttf} glyph) are cached too, as {@link #VANILLA}, so they
 * do not reach the native side every frame either. Entries not used for {@link #STALE_FRAMES}
 * frames go when the table fills; everything goes when the atlas epoch moves or fonts reload.
 */
final class PreparedTextCache {
	/** Cached verdict: let vanilla draw this string. */
	static final Object VANILLA = new Object();

	private static final int STALE_FRAMES = 600;
	private static final long MAX_BYTES = 32L * 1024 * 1024;

	private long[] keys = new long[1 << 13];
	private Object[] values = new Object[1 << 13];
	private int[] lengths = new int[1 << 13];
	private int[] colors = new int[1 << 13];
	private int[] backgrounds = new int[1 << 13];
	private int[] lastUsed = new int[1 << 13];
	private int size;
	private long bytes;
	private int frame;
	private long epoch = Long.MIN_VALUE;

	static long key(long hash, int length, int color, int background, boolean shadow) {
		long k = hash ^ (((long) color << 32) | (background & 0xFFFFFFFFL)) * 0x9E3779B97F4A7C15L;
		k ^= (long) length * 0xC2B2AE3D27D4EB4FL + (shadow ? 0x165667B19E3779F9L : 0);
		k ^= k >>> 31;
		return k == 0 ? 1 : k;
	}

	void nextFrame() {
		frame++;
	}

	Object get(long key, int length, int color, int background) {
		int mask = keys.length - 1;
		int i = (int) (key ^ (key >>> 32)) & mask;
		while (true) {
			long k = keys[i];
			if (k == 0) {
				return null;
			}
			if (k == key && lengths[i] == length && colors[i] == color && backgrounds[i] == background) {
				lastUsed[i] = frame;
				return values[i];
			}
			i = (i + 1) & mask;
		}
	}

	void put(long key, int length, int color, int background, Object value) {
		if ((size + 1) * 4 > keys.length * 3 || bytes > MAX_BYTES) {
			rebuild();
		}
		insert(key, length, color, background, value, frame);
	}

	private void insert(long key, int length, int color, int background, Object value, int used) {
		int mask = keys.length - 1;
		int i = (int) (key ^ (key >>> 32)) & mask;
		while (keys[i] != 0 && !(keys[i] == key && lengths[i] == length && colors[i] == color
				&& backgrounds[i] == background)) {
			i = (i + 1) & mask;
		}
		if (keys[i] == 0) {
			size++;
		} else if (values[i] instanceof TextGeometry old) {
			bytes -= old.bytes;
		}
		keys[i] = key;
		lengths[i] = length;
		colors[i] = color;
		backgrounds[i] = background;
		values[i] = value;
		lastUsed[i] = used;
		if (value instanceof TextGeometry g) {
			bytes += g.bytes;
		}
	}

	/** Drops stale entries, and grows the table if most entries are live. */
	private void rebuild() {
		long[] k = keys;
		Object[] v = values;
		int[] len = lengths, col = colors, bg = backgrounds, used = lastUsed;
		int live = 0;
		for (int i = 0; i < k.length; i++) {
			if (k[i] != 0 && frame - used[i] < STALE_FRAMES) {
				live++;
			}
		}
		boolean tooBig = bytes > MAX_BYTES;
		int cap = k.length;
		if (!tooBig && live * 2 > cap) {
			cap *= 2;
		}
		keys = new long[cap];
		values = new Object[cap];
		lengths = new int[cap];
		colors = new int[cap];
		backgrounds = new int[cap];
		lastUsed = new int[cap];
		size = 0;
		bytes = 0;
		int keepAge = tooBig ? STALE_FRAMES / 8 : STALE_FRAMES;
		for (int i = 0; i < k.length; i++) {
			if (k[i] != 0 && frame - used[i] < keepAge) {
				insert(k[i], len[i], col[i], bg[i], v[i], used[i]);
			}
		}
	}

	/** Drops everything if the atlas epoch moved since the last call. */
	void observeEpoch(long nativeEpoch) {
		if (nativeEpoch != epoch) {
			clear();
			epoch = nativeEpoch;
		}
	}

	int size() {
		return size;
	}

	void clear() {
		java.util.Arrays.fill(keys, 0);
		java.util.Arrays.fill(values, null);
		size = 0;
		bytes = 0;
	}
}
