package com.paradox.text;

import org.jspecify.annotations.Nullable;

/**
 * What is known about plain strings, by content: their width, and the sequence they are drawn
 * from. The debug screen builds every line again on every frame and asks for its width twice
 * before drawing it; finding the line here is one {@link String#hashCode} and one
 * {@link String#equals}, both over the whole string at once, instead of a walk over its
 * characters for each question.
 *
 * <p>Open addressing, at most half full. An entry remembers the frame it was made in and the
 * frame it was last used in: when the table fills, strings never asked for again after the
 * frame they appeared in (a line with a number that keeps changing) go first, then strings not
 * used for {@link #STALE_FRAMES} frames.
 */
final class PlainTextTable {
	/** Width of an entry nobody measured yet. */
	static final int UNKNOWN = Integer.MIN_VALUE;
	static final int STALE_FRAMES = 600;
	static final int MIN_SLOTS = 1 << 10;
	static final int MAX_SLOTS = 1 << 15;

	private String[] keys;
	private int[] widths;
	private Object[] kept;
	private int[] used;
	private int[] born;
	private int size;

	PlainTextTable() {
		allocate(MIN_SLOTS);
	}

	private void allocate(int slots) {
		keys = new String[slots];
		widths = new int[slots];
		kept = new Object[slots];
		used = new int[slots];
		born = new int[slots];
		size = 0;
	}

	private static int index(String s, int mask) {
		int h = s.hashCode() * 0x9E3779B9;
		return (h ^ (h >>> 16)) & mask;
	}

	/** Index of the entry for {@code s}, or -1. Valid until the next {@link #slot} or {@link #clear}. */
	int find(String s) {
		String[] k = keys;
		int mask = k.length - 1;
		for (int i = index(s, mask); ; i = (i + 1) & mask) {
			String e = k[i];
			if (e == null) {
				return -1;
			}
			if (e.equals(s)) {
				return i;
			}
		}
	}

	/** Index of the entry for {@code s}, made in {@code frame} with nothing known if it is new. */
	int slot(String s, int frame) {
		int i = find(s);
		if (i >= 0) {
			return i;
		}
		if ((size + 1) * 2 > keys.length) {
			evict(frame);
		}
		return insert(s, UNKNOWN, null, frame, frame);
	}

	private int insert(String s, int width, @Nullable Object value, int usedIn, int bornIn) {
		String[] k = keys;
		int mask = k.length - 1;
		int i = index(s, mask);
		while (k[i] != null) {
			i = (i + 1) & mask;
		}
		k[i] = s;
		widths[i] = width;
		kept[i] = value;
		used[i] = usedIn;
		born[i] = bornIn;
		size++;
		return i;
	}

	private static boolean live(int used, int born, int frame) {
		return frame - used < STALE_FRAMES && (used != born || frame - born < 2);
	}

	/** Makes room: keeps what is live, in a larger table if that is most of this one. */
	private void evict(int frame) {
		String[] k = keys;
		int[] w = widths;
		Object[] v = kept;
		int[] u = used;
		int[] b = born;
		int live = 0;
		for (int i = 0; i < k.length; i++) {
			if (k[i] != null && live(u[i], b[i], frame)) {
				live++;
			}
		}
		int slots = k.length;
		while (live * 4 > slots && slots < MAX_SLOTS) {
			slots *= 2;
		}
		// At the largest size and still crowded: only what this frame used stays.
		boolean crowded = live * 4 > slots;
		allocate(slots);
		for (int i = 0; i < k.length; i++) {
			if (k[i] != null && (crowded ? u[i] == frame : live(u[i], b[i], frame))) {
				insert(k[i], w[i], v[i], u[i], b[i]);
			}
		}
		if ((size + 1) * 2 > slots) {
			allocate(slots);
		}
	}

	int width(int i) {
		return widths[i];
	}

	void width(int i, int width) {
		widths[i] = width;
	}

	@Nullable Object kept(int i) {
		return kept[i];
	}

	void keep(int i, @Nullable Object value) {
		kept[i] = value;
	}

	/** Whether the entry was made in an earlier frame than {@code frame}: the string repeats. */
	boolean seenBefore(int i, int frame) {
		return born[i] != frame;
	}

	void touch(int i, int frame) {
		used[i] = frame;
	}

	/** Lets go of what entries unused for {@link #STALE_FRAMES} frames keep; their widths stay. */
	void release(int frame) {
		if (size == 0) {
			return;
		}
		Object[] v = kept;
		for (int i = 0; i < v.length; i++) {
			if (v[i] != null && frame - used[i] >= STALE_FRAMES) {
				v[i] = null;
			}
		}
	}

	int size() {
		return size;
	}

	int slots() {
		return keys.length;
	}

	void clear() {
		if (size != 0) {
			java.util.Arrays.fill(keys, null);
			java.util.Arrays.fill(kept, null);
			size = 0;
		}
	}
}
