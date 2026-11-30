package com.paradox.text;

import org.junit.jupiter.api.DisplayName;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

/**
 * {@link TextSnapshot#same} on texts as {@code TextHasher} records them: a code point and a style
 * index per glyph. Styles are compared with {@code equals}, so records stand in for them here.
 */
class TextSnapshotTest {
	/** What a style looks like, and what a click on it does. */
	private record Look(String color, String click) {
	}

	private static final int FIRST = 0x80000000;

	private static TextSnapshot snapshot(int[] glyphs, Object... styles) {
		return new TextSnapshot(glyphs, styles, glyphs.length / 2, styles.length);
	}

	@Test
	@DisplayName("the same code points in equal styles are the same text, however they are cut into runs")
	void equalStylesInOtherObjects() {
		TextSnapshot kept = snapshot(new int[] {'a' | FIRST, 0, 'b', 0, 'c', 1}, new Look("red", null), new Look("blue", "/go"));
		// Rebuilt the next frame: new style objects, and one run of red split in two.
		int[] glyphs = {'a' | FIRST, 0, 'b', 1, 'c', 2, 0, 0, 0, 0};
		Object[] styles = {new Look("red", null), new Look("red", null), new Look("blue", "/go"), null};
		assertTrue(kept.same(glyphs, styles, 3));
	}

	@Test
	@DisplayName("text that looks the same but does something else on a click is another text")
	void otherClickIsAnotherText() {
		TextSnapshot kept = snapshot(new int[] {'N' | FIRST, 0, 'e', 0}, new Look("blue", "page 2"));
		assertTrue(kept.same(new int[] {'N' | FIRST, 0, 'e', 0}, new Object[] {new Look("blue", "page 2")}, 2));
		assertFalse(kept.same(new int[] {'N' | FIRST, 0, 'e', 0}, new Object[] {new Look("blue", "page 3")}, 2));
		assertFalse(kept.same(new int[] {'N' | FIRST, 0, 'e', 1},
				new Object[] {new Look("blue", "page 2"), new Look("blue", null)}, 2));
	}

	@Test
	@DisplayName("another code point, another length or another piece boundary is another text")
	void otherContent() {
		Object style = new Look("white", null);
		TextSnapshot kept = snapshot(new int[] {'a' | FIRST, 0, 'b', 0}, style);
		Object[] styles = {style};
		assertTrue(kept.same(new int[] {'a' | FIRST, 0, 'b', 0}, styles, 2));
		assertFalse(kept.same(new int[] {'a' | FIRST, 0, 'c', 0}, styles, 2));
		assertFalse(kept.same(new int[] {'a' | FIRST, 0, 'b', 0, 'c', 0}, styles, 3));
		assertFalse(kept.same(new int[] {'a' | FIRST, 0}, styles, 1));
		assertFalse(kept.same(new int[] {'a' | FIRST, 0, 'b' | FIRST, 0}, styles, 2));
	}

	@Test
	@DisplayName("the snapshot is a copy: the recorder's arrays are reused for the next text")
	void copiesItsArrays() {
		int[] glyphs = {'a' | FIRST, 0, 'b', 0};
		Object[] styles = {new Look("white", null)};
		TextSnapshot kept = new TextSnapshot(glyphs, styles, 2, 1);
		glyphs[2] = 'z';
		styles[0] = new Look("black", null);
		assertFalse(kept.same(glyphs, styles, 2));
		assertTrue(kept.same(new int[] {'a' | FIRST, 0, 'b', 0}, new Object[] {new Look("white", null)}, 2));
	}

	@Test
	@DisplayName("an empty text is the same as an empty text")
	void empty() {
		TextSnapshot kept = new TextSnapshot(new int[8], new Object[4], 0, 0);
		assertTrue(kept.same(new int[8], new Object[4], 0));
		assertFalse(kept.same(new int[] {'a', 0}, new Object[] {"s"}, 1));
	}
}
