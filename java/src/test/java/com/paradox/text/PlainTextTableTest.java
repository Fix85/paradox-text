package com.paradox.text;

import org.junit.jupiter.api.DisplayName;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertTrue;

class PlainTextTableTest {
	/** A string with the content of {@code s} that is not {@code s}: every frame builds its lines anew. */
	private static String again(String s) {
		return new StringBuilder(s).toString();
	}

	@Test
	@DisplayName("a string is found by its content, whichever object holds it")
	void foundByContent() {
		PlainTextTable table = new PlainTextTable();
		assertEquals(-1, table.find("XYZ: 1.000 / 64.00000 / -3.500"));
		int i = table.slot("XYZ: 1.000 / 64.00000 / -3.500", 1);
		assertEquals(PlainTextTable.UNKNOWN, table.width(i));
		assertNull(table.kept(i));
		table.width(i, 152);
		Object sequence = new Object();
		table.keep(i, sequence);

		int j = table.find(again("XYZ: 1.000 / 64.00000 / -3.500"));
		assertEquals(i, j);
		assertEquals(152, table.width(j));
		assertSame(sequence, table.kept(j));
		assertEquals(i, table.slot(again("XYZ: 1.000 / 64.00000 / -3.500"), 2));
		assertEquals(-1, table.find("XYZ: 1.000 / 64.00000 / -3.501"));
		assertEquals(-1, table.find(""));
		assertEquals(1, table.size());
	}

	@Test
	@DisplayName("a width may be negative: only an entry nobody measured is unknown")
	void negativeWidthIsAWidth() {
		PlainTextTable table = new PlainTextTable();
		int i = table.slot("\uE000", 1);
		table.width(i, -8);
		assertEquals(-8, table.width(table.find(again("\uE000"))));
	}

	@Test
	@DisplayName("a string repeats once it is seen in a later frame than it appeared in")
	void repeatsFromTheNextFrame() {
		PlainTextTable table = new PlainTextTable();
		int i = table.slot("60 fps", 4);
		assertFalse(table.seenBefore(i, 4));
		assertTrue(table.seenBefore(table.slot(again("60 fps"), 5), 5));
	}

	@Test
	@DisplayName("lines that change every frame go when the table fills, lines that stay are kept")
	void changingLinesDoNotPushOutTheRest() {
		PlainTextTable table = new PlainTextTable();
		for (int line = 0; line < 40; line++) {
			table.width(table.slot("static line " + line, 0), line);
		}
		for (int frame = 1; frame <= 400; frame++) {
			for (int line = 0; line < 40; line++) {
				int i = table.find("static line " + line);
				assertTrue(i >= 0, "static line lost in frame " + frame);
				assertEquals(line, table.width(i));
				table.touch(i, frame);
			}
			for (int line = 0; line < 12; line++) {
				String changing = "XYZ: " + frame + "." + line;
				assertEquals(-1, table.find(changing));
				int i = table.slot(changing, frame);
				table.width(i, frame);
				// Asked for again within its frame, like the debug screen does.
				assertEquals(frame, table.width(table.find(again(changing))));
			}
		}
		assertEquals(PlainTextTable.MIN_SLOTS, table.slots());
		assertTrue(table.size() <= PlainTextTable.MIN_SLOTS / 2);
	}

	@Test
	@DisplayName("the table grows while most of what it holds is in use")
	void growsForLiveStrings() {
		PlainTextTable table = new PlainTextTable();
		int n = 5000;
		for (int i = 0; i < n; i++) {
			table.width(table.slot("name " + i, 0), i);
		}
		assertEquals(n, table.size());
		for (int frame = 1; frame < 3; frame++) {
			for (int i = 0; i < n; i++) {
				int at = table.find("name " + i);
				assertEquals(i, table.width(at));
				table.touch(at, frame);
			}
		}
		assertTrue(table.slots() >= n * 2);
	}

	@Test
	@DisplayName("strings unused for 600 frames go when the table fills")
	void staleStringsGo() {
		PlainTextTable table = new PlainTextTable();
		for (int i = 0; i < 300; i++) {
			table.touch(table.slot("old " + i, 0), 1);
		}
		int frame = 1 + PlainTextTable.STALE_FRAMES;
		table.touch(table.find("old 7"), frame);
		for (int i = 0; i < 300; i++) {
			table.slot("new " + i, frame);
		}
		assertTrue(table.find("old 7") >= 0);
		assertEquals(-1, table.find("old 8"));
		assertTrue(table.find("new 0") >= 0);
		assertTrue(table.find("new 299") >= 0);
		assertEquals(301, table.size());
	}

	@Test
	@DisplayName("what a string unused for 600 frames keeps is let go, its width stays")
	void releasesWhatStaleStringsKeep() {
		PlainTextTable table = new PlainTextTable();
		int old = table.slot("closed screen", 0);
		table.width(old, 70);
		table.keep(old, new Object());
		int shown = table.slot("shown", 0);
		Object sequence = new Object();
		table.keep(shown, sequence);
		table.touch(shown, PlainTextTable.STALE_FRAMES);

		table.release(PlainTextTable.STALE_FRAMES - 1);
		assertTrue(table.kept(old) != null);
		table.release(PlainTextTable.STALE_FRAMES);
		assertNull(table.kept(table.find("closed screen")));
		assertEquals(70, table.width(table.find("closed screen")));
		assertSame(sequence, table.kept(table.find("shown")));
	}

	@Test
	@DisplayName("more strings in one frame than the table may hold: it starts over instead of filling up")
	void neverFull() {
		PlainTextTable table = new PlainTextTable();
		int n = PlainTextTable.MAX_SLOTS * 2;
		for (int i = 0; i < n; i++) {
			int at = table.slot("s" + i, 9);
			assertEquals(at, table.find("s" + i));
			assertTrue(table.size() * 2 <= table.slots());
		}
		assertEquals(PlainTextTable.MAX_SLOTS, table.slots());
	}
}
