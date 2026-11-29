package com.paradox.text;

import net.minecraft.network.chat.FontDescription;
import net.minecraft.network.chat.Style;
import net.minecraft.network.chat.TextColor;
import net.minecraft.util.FormattedCharSink;

import java.util.Arrays;

/**
 * The only pass over a {@code FormattedCharSequence}: a 64-bit hash of code points, index-0 marks
 * and style contents for {@link PreparedTextCache}, and the code points and style objects
 * themselves in plain arrays, so a cache miss never walks the text again ({@link TextEncoder}
 * turns them into the native input).
 *
 * <p>Per glyph this is two array stores and a multiply; per style change a few field reads. Styles
 * are hashed by content (font id, colour, shadow colour, flags), so a component rebuilt every frame
 * with equal styles still hits.
 */
final class TextHasher implements FormattedCharSink {
	private static final long PRIME = 0x9E3779B97F4A7C15L;

	long hash;
	int length;
	/** Something only vanilla draws: a sprite or player-head font. */
	boolean vanilla;
	/** {@code §k}: the text changes every frame. */
	boolean obfuscated;

	/** Code point with bit 31 set for index 0, then style index, per glyph. */
	int[] glyphs = new int[512];
	Style[] styles = new Style[16];
	int styleCount;

	private Style lastStyle;
	private long styleMix;

	/**
	 * The style mixed last, across strings, with its results. A {@code Style} never changes, and
	 * most strings are drawn in the same style object as the one before ({@code Style.EMPTY} for
	 * every plain string), so their first glyph finds the work done.
	 */
	private Style mixedStyle;
	private long mixedMix;
	private boolean mixedObfuscated;

	void reset() {
		hash = 0x84222325CBF29CE4L;
		length = 0;
		vanilla = false;
		obfuscated = false;
		lastStyle = null;
		styleCount = 0;
	}

	@Override
	public boolean accept(int index, Style style, int codepoint) {
		if (style != lastStyle && !mixStyle(style)) {
			return false;
		}
		int at = length * 2;
		if (at + 2 > glyphs.length) {
			glyphs = Arrays.copyOf(glyphs, glyphs.length * 2);
		}
		int cp = index == 0 ? codepoint | 0x80000000 : codepoint;
		glyphs[at] = cp;
		glyphs[at + 1] = styleCount - 1;
		hash = (Long.rotateLeft(hash, 25) ^ (cp ^ styleMix)) * PRIME;
		length++;
		return true;
	}

	private boolean mixStyle(Style style) {
		lastStyle = style;
		if (style == mixedStyle) {
			styleMix = mixedMix;
			if (mixedObfuscated) {
				obfuscated = true;
			}
		} else {
			FontDescription font = style.getFont();
			int fontHash;
			if (font instanceof FontDescription.Resource res) {
				fontHash = res.id().hashCode();
			} else if (font == null) {
				fontHash = 0;
			} else {
				vanilla = true;
				return false;
			}
			boolean obf = style.isObfuscated();
			if (obf) {
				obfuscated = true;
			}
			TextColor tc = style.getColor();
			Integer sc = style.getShadowColor();
			int flags = (style.isBold() ? 1 : 0) | (style.isItalic() ? 2 : 0) | (style.isUnderlined() ? 4 : 0)
					| (style.isStrikethrough() ? 8 : 0) | (obf ? 16 : 0)
					| (tc != null ? 32 : 0) | (sc != null ? 64 : 0);
			long m = fontHash;
			m = m * 0x100000001B3L + (tc != null ? tc.getValue() : 0);
			m = m * 0x100000001B3L + (sc != null ? sc : 0);
			m = (m * 0x100000001B3L + flags) * PRIME;
			styleMix = (m ^ (m >>> 29)) << 32;
			mixedStyle = style;
			mixedMix = styleMix;
			mixedObfuscated = obf;
		}
		if (styleCount == styles.length) {
			styles = Arrays.copyOf(styles, styles.length * 2);
		}
		styles[styleCount++] = style;
		return true;
	}
}
