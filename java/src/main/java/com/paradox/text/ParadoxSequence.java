package com.paradox.text;

import net.minecraft.util.FormattedCharSequence;
import net.minecraft.util.FormattedCharSink;
import org.jspecify.annotations.Nullable;

/**
 * A sequence the caches hand out in place of vanilla's: the same glyphs and styles to every
 * sink ({@link #accept} is vanilla's own sequence), and one object for as long as the text
 * repeats. That identity is what makes repeated text cheap. What was worked out for the
 * sequence the last time (its hash, its width, the text prepared from it) is kept on it, so
 * the next frame's {@code Font.width} and {@code Font.prepareText} of the same line are a few
 * field reads: no walk over the characters, no table lookup and nothing allocated.
 *
 * <p>Everything but {@link #accept} is used on the render thread only.
 */
final class ParadoxSequence implements FormattedCharSequence {
	private final FormattedCharSequence text;

	/** {@link TextHasher}'s results for the text, once it was walked. */
	boolean hashed;
	long hash;
	int length;
	boolean vanilla;
	boolean obfuscated;

	/** Vanilla's width, valid while {@link #widthGeneration} is {@link TextMeasureCache}'s. */
	int width;
	int widthGeneration;

	/**
	 * The text as it was prepared last ({@code null}: vanilla draws it), valid for the colour,
	 * background and shadow it was asked with while {@link #preparedGeneration} is
	 * {@link PreparedTextCache}'s.
	 */
	@Nullable ParadoxPreparedText prepared;
	private int preparedGeneration;
	private int color;
	private int background;
	private boolean shadow;

	private ParadoxSequence(FormattedCharSequence text) {
		this.text = text;
	}

	/** {@code text} to hand out; the empty sequence and {@code null} stay what they are. */
	static @Nullable FormattedCharSequence of(@Nullable FormattedCharSequence text) {
		if (text == null || text == FormattedCharSequence.EMPTY || text instanceof ParadoxSequence) {
			return text;
		}
		return new ParadoxSequence(text);
	}

	@Override
	public boolean accept(FormattedCharSink sink) {
		return text.accept(sink);
	}

	void remember(long hash, int length, boolean vanilla, boolean obfuscated) {
		this.hash = hash;
		this.length = length;
		this.vanilla = vanilla;
		this.obfuscated = obfuscated;
		this.hashed = true;
	}

	boolean preparedFor(int generation, int color, int background, boolean shadow) {
		return preparedGeneration == generation && this.color == color && this.background == background
				&& this.shadow == shadow;
	}

	void keep(@Nullable ParadoxPreparedText prepared, int generation, int color, int background, boolean shadow) {
		this.prepared = prepared;
		this.preparedGeneration = generation;
		this.color = color;
		this.background = background;
		this.shadow = shadow;
	}
}
