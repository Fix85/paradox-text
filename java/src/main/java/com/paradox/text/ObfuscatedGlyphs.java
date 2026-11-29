package com.paradox.text;

/**
 * How many glyphs of one width {@code §k} text picks from on vanilla's path.
 *
 * <p>Vanilla's {@code FontSet.getRandomGlyph} picks any glyph of the same advance, and with the
 * Unicode font in the set that is thousands of them per width. Every one it has not drawn before
 * is baked and stitched into the glyph atlas the frame it is first picked, so an obfuscated line
 * on a server scoreboard keeps baking and uploading new glyphs for minutes, mid-frame. Limited to
 * the first {@value #CAP} of each width, the atlas warms up once and then holds still. The text
 * looks the same: still a random glyph of the same width every frame, just from a smaller pool.
 *
 * <p>The same cap Lunar puts there. {@code -Dparadox.fontRandomCap=off} restores vanilla's pool.
 */
public final class ObfuscatedGlyphs {
	/** Glyphs per width {@code §k} picks from. */
	public static final int CAP = 256;

	private static final boolean ON = !"off".equalsIgnoreCase(System.getProperty("paradox.fontRandomCap", ""));

	private ObfuscatedGlyphs() {
	}

	/** The bound handed to {@code RandomSource.nextInt} for a width with {@code count} glyphs. */
	public static int bound(int count) {
		return bound(count, ON);
	}

	static int bound(int count, boolean on) {
		return on && count > CAP ? CAP : count;
	}
}
