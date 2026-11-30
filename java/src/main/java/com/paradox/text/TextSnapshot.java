package com.paradox.text;

import org.jspecify.annotations.Nullable;

import java.util.Arrays;

/**
 * The content of a text as {@link TextHasher} recorded it, kept next to a cached result that
 * carries the text's styles (the lines of a wrap, a sequence in visual order). A hit on the hash
 * alone is not enough for those: {@link TextHasher} hashes what a style looks like, and two
 * texts that look alike can still differ in what a click or a hover on them does. The result is
 * handed out only to a text with the same code points and equal styles throughout.
 */
final class TextSnapshot {
	/** Code point (bit 31 for index 0) and style index per glyph, as in {@link TextHasher#glyphs}. */
	private final int[] glyphs;
	private final Object[] styles;
	/** What was computed from the text. */
	@Nullable Object value;

	TextSnapshot(int[] glyphs, Object[] styles, int length, int styleCount) {
		this.glyphs = Arrays.copyOf(glyphs, length * 2);
		this.styles = Arrays.copyOf(styles, styleCount, Object[].class);
	}

	/**
	 * Whether the text recorded in {@code glyphs} and {@code styles} ({@code length} glyphs) is
	 * this one: the same code points in the same order, each in an equal style. How the text is
	 * cut into runs of one style object does not matter.
	 */
	boolean same(int[] glyphs, Object[] styles, int length) {
		int[] mine = this.glyphs;
		if (mine.length != length * 2) {
			return false;
		}
		int lastMine = -1;
		int lastTheirs = -1;
		for (int i = 0; i < mine.length; i += 2) {
			if (mine[i] != glyphs[i]) {
				return false;
			}
			int a = mine[i + 1];
			int b = glyphs[i + 1];
			if (a != lastMine || b != lastTheirs) {
				Object x = this.styles[a];
				Object y = styles[b];
				if (x != y && !x.equals(y)) {
					return false;
				}
				lastMine = a;
				lastTheirs = b;
			}
		}
		return true;
	}
}
