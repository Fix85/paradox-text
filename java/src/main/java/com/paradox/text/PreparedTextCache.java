package com.paradox.text;

/**
 * Render-thread cache of prepared strings: {@link TextGeometry} by what changes the quads (code
 * points, styles, base colour, background, shadow), independent of position.
 *
 * <p>An open-addressing table on a 64-bit key: a lookup is a few array reads and no allocation.
 * Each entry also keeps the fields the key was mixed from and is checked against them, so two
 * strings can only meet on a full 64-bit collision of the same length, colour and background.
 * An entry's key, those fields and its frame of last use sit side by side in one array, so a hit
 * reads one place in it and one reference, whatever the size of the table.
 *
 * <p>A string enters the table the second frame it is drawn. Until then it waits in a small
 * nursery, where a string that was not drawn again in the frame after it came gives up its
 * place: a line that changes every frame (coordinates and counters on the debug screen) is
 * prepared once, drawn, and gone with its slot, instead of staying in the table for
 * {@link #STALE_FRAMES} frames next to the text that does repeat.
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
	/**
	 * Longs per entry of {@link #table}: the key (0 for a free entry), then colour and background,
	 * then length and frame of last use, each pair as the high and low half of one long.
	 */
	private static final int ENTRY = 3;
	/** Entries of the nursery, a power of two. */
	static final int NURSERY = 1024;

	private long[] table = new long[(1 << 13) * ENTRY];
	/** One value per entry; its length is the capacity, a power of two. */
	private Object[] values = new Object[1 << 13];
	/** The nursery, laid out like {@link #table}; the frame is the one the string was put in. */
	private final long[] young = new long[NURSERY * ENTRY];
	private final Object[] youngValues = new Object[NURSERY];
	private int size;
	private long bytes;
	private int frame;
	private long epoch = Long.MIN_VALUE;
	private int generation = 1;

	static long key(long hash, int length, int color, int background, boolean shadow) {
		long k = hash ^ (((long) color << 32) | (background & 0xFFFFFFFFL)) * 0x9E3779B97F4A7C15L;
		k ^= (long) length * 0xC2B2AE3D27D4EB4FL + (shadow ? 0x165667B19E3779F9L : 0);
		k ^= k >>> 31;
		return k == 0 ? 1 : k;
	}

	private static long pair(int high, int low) {
		return ((long) high << 32) | (low & 0xFFFFFFFFL);
	}

	void nextFrame() {
		frame++;
	}

	/**
	 * Moves whenever everything cached stops being valid (atlas epoch, font reload). What was
	 * handed out under an earlier value must not be drawn again; never 0.
	 */
	int generation() {
		return generation;
	}

	Object get(long key, int length, int color, int background) {
		long tint = pair(color, background);
		int i = find(key, tint, length);
		if (i >= 0) {
			table[i * ENTRY + 2] = pair(length, frame);
			return values[i];
		}
		return young(key, tint, length);
	}

	/** Index of the entry in the table, or -1. */
	private int find(long key, long tint, int length) {
		long[] t = table;
		int mask = values.length - 1;
		int i = (int) (key ^ (key >>> 32)) & mask;
		while (true) {
			int at = i * ENTRY;
			long k = t[at];
			if (k == 0) {
				return -1;
			}
			if (k == key && t[at + 1] == tint && (int) (t[at + 2] >>> 32) == length) {
				return i;
			}
			i = (i + 1) & mask;
		}
	}

	private static int youngIndex(long key) {
		return (int) (key ^ (key >>> 29)) & (NURSERY - 1);
	}

	/** The nursery's answer; a string found there in a later frame than it was put moves to the table. */
	private Object young(long key, long tint, int length) {
		int i = youngIndex(key);
		int at = i * ENTRY;
		long[] y = young;
		if (key == 0 || y[at] != key || y[at + 1] != tint || (int) (y[at + 2] >>> 32) != length) {
			return null;
		}
		Object value = youngValues[i];
		if ((int) y[at + 2] != frame) {
			y[at] = 0;
			youngValues[i] = null;
			admit(key, tint, length, value);
		}
		return value;
	}

	/** Keeps {@code value} for a string {@link #get} did not have. */
	void put(long key, int length, int color, int background, Object value) {
		long tint = pair(color, background);
		int i = find(key, tint, length);
		if (i >= 0) {
			if (values[i] instanceof TextGeometry old) {
				bytes -= old.bytes;
			}
			if (value instanceof TextGeometry g) {
				bytes += g.bytes;
			}
			values[i] = value;
			table[i * ENTRY + 2] = pair(length, frame);
			return;
		}
		i = youngIndex(key);
		int at = i * ENTRY;
		long[] y = young;
		boolean same = y[at] == key && y[at + 1] == tint && (int) (y[at + 2] >>> 32) == length;
		if (!same && y[at] != 0 && frame - (int) y[at + 2] < 2) {
			// Another string waits here since this frame or the last, and may be drawn again before
			// this frame ends. It keeps the place: were the newer string to take it, two strings
			// drawn in the same order every frame would push each other out for ever. This one is
			// prepared again next time, when the place is free.
			return;
		}
		y[at] = key;
		y[at + 1] = tint;
		y[at + 2] = pair(length, frame);
		youngValues[i] = value;
	}

	/** Puts a string straight into the table, as {@link #get} does for one that repeats. */
	void admit(long key, int length, int color, int background, Object value) {
		admit(key, pair(color, background), length, value);
	}

	private void admit(long key, long tint, int length, Object value) {
		if ((size + 1) * 4 > values.length * 3 || bytes > MAX_BYTES) {
			rebuild();
		}
		insert(key, tint, pair(length, frame), value);
	}

	/** {@code tint} is colour and background, {@code stamp} length and frame of last use. */
	private void insert(long key, long tint, long stamp, Object value) {
		long[] t = table;
		int mask = values.length - 1;
		int i = (int) (key ^ (key >>> 32)) & mask;
		int at = i * ENTRY;
		while (t[at] != 0 && !(t[at] == key && t[at + 1] == tint && (t[at + 2] >>> 32) == (stamp >>> 32))) {
			i = (i + 1) & mask;
			at = i * ENTRY;
		}
		if (t[at] == 0) {
			size++;
		} else if (values[i] instanceof TextGeometry old) {
			bytes -= old.bytes;
		}
		t[at] = key;
		t[at + 1] = tint;
		t[at + 2] = stamp;
		values[i] = value;
		if (value instanceof TextGeometry g) {
			bytes += g.bytes;
		}
	}

	/** Drops stale entries, and grows the table if most entries are live. */
	private void rebuild() {
		long[] t = table;
		Object[] v = values;
		int live = 0;
		for (int i = 0; i < v.length; i++) {
			if (t[i * ENTRY] != 0 && frame - (int) t[i * ENTRY + 2] < STALE_FRAMES) {
				live++;
			}
		}
		boolean tooBig = bytes > MAX_BYTES;
		int cap = v.length;
		if (!tooBig && live * 2 > cap) {
			cap *= 2;
		}
		table = new long[cap * ENTRY];
		values = new Object[cap];
		size = 0;
		bytes = 0;
		int keepAge = tooBig ? STALE_FRAMES / 8 : STALE_FRAMES;
		for (int i = 0; i < v.length; i++) {
			int at = i * ENTRY;
			if (t[at] != 0 && frame - (int) t[at + 2] < keepAge) {
				insert(t[at], t[at + 1], t[at + 2], v[i]);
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

	/** Strings in the table; the nursery is not counted. */
	int size() {
		return size;
	}

	void clear() {
		if (size != 0) {
			java.util.Arrays.fill(table, 0L);
			java.util.Arrays.fill(values, null);
		}
		java.util.Arrays.fill(young, 0L);
		java.util.Arrays.fill(youngValues, null);
		size = 0;
		bytes = 0;
		generation++;
		if (generation == 0) {
			generation = 1;
		}
	}
}
