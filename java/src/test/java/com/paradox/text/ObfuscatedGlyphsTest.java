package com.paradox.text;

import org.junit.jupiter.api.DisplayName;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;

class ObfuscatedGlyphsTest {
	@Test
	@DisplayName("a width with more glyphs than the cap picks from the cap")
	void bigWidthIsCapped() {
		assertEquals(ObfuscatedGlyphs.CAP, ObfuscatedGlyphs.bound(40_000, true));
		assertEquals(ObfuscatedGlyphs.CAP, ObfuscatedGlyphs.bound(ObfuscatedGlyphs.CAP + 1, true));
	}

	@Test
	@DisplayName("a width at or under the cap keeps vanilla's bound")
	void smallWidthIsVanilla() {
		assertEquals(ObfuscatedGlyphs.CAP, ObfuscatedGlyphs.bound(ObfuscatedGlyphs.CAP, true));
		assertEquals(95, ObfuscatedGlyphs.bound(95, true));
		assertEquals(1, ObfuscatedGlyphs.bound(1, true));
	}

	@Test
	@DisplayName("switched off, every bound is vanilla's")
	void offIsVanilla() {
		assertEquals(40_000, ObfuscatedGlyphs.bound(40_000, false));
	}

	@Test
	@DisplayName("by default the cap is on")
	void onByDefault() {
		assertEquals(ObfuscatedGlyphs.CAP, ObfuscatedGlyphs.bound(1_000));
	}
}
