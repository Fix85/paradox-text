package com.paradox.text;

import net.minecraft.locale.Language;
import net.minecraft.network.chat.FormattedText;
import net.minecraft.network.chat.Style;
import net.minecraft.util.FormattedCharSequence;
import net.minecraft.util.StringDecomposer;

import java.util.Arrays;
import java.util.List;

/**
 * {@code Font.width} and {@code Font.split} results by text content, for the main font on the
 * render thread. The tab list, scoreboard and chat measure the same names on every frame; vanilla
 * looks up every code point's glyph each time (and compares font ids per character to do it).
 *
 * <p>The key is {@link TextHasher}'s content hash: code points and style contents (font, bold and
 * the rest), so equal text in rebuilt components still hits. Values are vanilla's own results,
 * computed once on a miss. Cleared on every font reload and language change.
 */
public final class TextMeasureCache {
	private static final int CAP = 1 << 14;
	private static final long SPLIT = 0x5851F42D4C957F2DL;

	private long[] keys = new long[CAP * 2];
	private int[] widths = new int[CAP * 2];
	private Object[] lists = new Object[CAP * 2];
	private int[] lengths = new int[CAP * 2];
	private int size;
	private Language language;

	private final TextHasher hasher = new TextHasher();

	/** Content key of a string with formatting codes, or 0 when it cannot be keyed. */
	public long key(String s) {
		hasher.reset();
		StringDecomposer.iterateFormatted(s, Style.EMPTY, hasher);
		return done();
	}

	public long key(FormattedText t) {
		hasher.reset();
		StringDecomposer.iterateFormatted(t, Style.EMPTY, hasher);
		return done();
	}

	public long key(FormattedCharSequence t) {
		hasher.reset();
		t.accept(hasher);
		return done();
	}

	public int length() {
		return hasher.length;
	}

	private long done() {
		if (hasher.vanilla) {
			return 0;
		}
		Language now = Language.getInstance();
		if (now != language) {
			clear();
			language = now;
		}
		long k = hasher.hash ^ (long) hasher.length * 0xC2B2AE3D27D4EB4FL;
		return k == 0 ? 1 : k;
	}

	/** Cached width, or -1. */
	public int width(long key, int length) {
		int i = find(key, length);
		return i >= 0 ? widths[i] : -1;
	}

	public void putWidth(long key, int length, int width) {
		int i = slot(key, length);
		widths[i] = width;
	}

	@SuppressWarnings("unchecked")
	public List<FormattedCharSequence> split(long key, int length, int maxWidth) {
		int i = find(splitKey(key, maxWidth), length);
		return i >= 0 ? (List<FormattedCharSequence>) lists[i] : null;
	}

	public void putSplit(long key, int length, int maxWidth, List<FormattedCharSequence> lines) {
		int i = slot(splitKey(key, maxWidth), length);
		lists[i] = List.copyOf(lines);
	}

	private static long splitKey(long key, int maxWidth) {
		long k = (key ^ SPLIT) + maxWidth * 0x9E3779B97F4A7C15L;
		return k == 0 ? 1 : k;
	}

	private int find(long key, int length) {
		int mask = keys.length - 1;
		for (int i = (int) (key ^ (key >>> 32)) & mask; ; i = (i + 1) & mask) {
			long k = keys[i];
			if (k == 0) {
				return -1;
			}
			if (k == key && lengths[i] == length) {
				return i;
			}
		}
	}

	private int slot(long key, int length) {
		if (size >= CAP) {
			clear();
		}
		int mask = keys.length - 1;
		int i = (int) (key ^ (key >>> 32)) & mask;
		while (keys[i] != 0 && !(keys[i] == key && lengths[i] == length)) {
			i = (i + 1) & mask;
		}
		if (keys[i] == 0) {
			size++;
			keys[i] = key;
			lengths[i] = length;
		}
		return i;
	}

	void clear() {
		Arrays.fill(keys, 0);
		Arrays.fill(lists, null);
		size = 0;
	}
}
