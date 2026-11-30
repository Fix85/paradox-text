package com.paradox.text;

import org.junit.jupiter.api.DisplayName;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertTrue;

class PreparedTextCacheTest {
	private static final int WHITE = 0xFFFFFFFF;

	/** A key as the engine mixes it, for string number {@code i}. */
	private static long key(int i, int length, int color, int background) {
		return PreparedTextCache.key(i * 0x9E3779B97F4A7C15L, length, color, background, true);
	}

	@Test
	@DisplayName("a hit needs the key and the length, colour and background it was mixed from")
	void hitChecksEveryField() {
		PreparedTextCache cache = new PreparedTextCache();
		TextGeometry g = TextGeometryTest.read(TextGeometryTest.output(1, 2, 2));
		long key = key(1, 5, WHITE, 0);
		assertNull(cache.get(key, 5, WHITE, 0));
		cache.admit(key, 5, WHITE, 0, g);
		assertSame(g, cache.get(key, 5, WHITE, 0));
		assertNull(cache.get(key, 6, WHITE, 0));
		assertNull(cache.get(key, 5, 0xFFFFFFFE, 0));
		assertNull(cache.get(key, 5, WHITE, 1));
		// Colour and background are not interchangeable, with or without their sign bits.
		assertNull(cache.get(key, 5, 0, WHITE));
		assertNull(cache.get(key + 1, 5, WHITE, 0));
		assertEquals(1, cache.size());
	}

	@Test
	@DisplayName("strings that share a 64-bit key but not the fields live side by side")
	void sameKeyOtherFieldsIsAnotherEntry() {
		PreparedTextCache cache = new PreparedTextCache();
		TextGeometry a = TextGeometryTest.read(TextGeometryTest.output(1, 2, 2));
		TextGeometry b = TextGeometryTest.read(TextGeometryTest.output(1, 3, 2));
		long key = key(2, 5, WHITE, 0);
		cache.admit(key, 5, WHITE, 0, a);
		cache.admit(key, 6, WHITE, 0, PreparedTextCache.VANILLA);
		cache.admit(key, 5, 0, WHITE, b);
		assertSame(a, cache.get(key, 5, WHITE, 0));
		assertSame(PreparedTextCache.VANILLA, cache.get(key, 6, WHITE, 0));
		assertSame(b, cache.get(key, 5, 0, WHITE));
		assertEquals(3, cache.size());
		// The same string again replaces its entry.
		cache.put(key, 5, WHITE, 0, b);
		assertSame(b, cache.get(key, 5, WHITE, 0));
		assertEquals(3, cache.size());
	}

	@Test
	@DisplayName("every entry in use survives the table growing")
	void liveEntriesSurviveGrowth() {
		PreparedTextCache cache = new PreparedTextCache();
		int n = 20_000;
		for (int i = 0; i < n; i++) {
			cache.admit(key(i, i & 63, i, ~i), i & 63, i, ~i, Integer.valueOf(i));
		}
		assertEquals(n, cache.size());
		for (int i = 0; i < n; i++) {
			assertEquals(Integer.valueOf(i), cache.get(key(i, i & 63, i, ~i), i & 63, i, ~i));
		}
	}

	@Test
	@DisplayName("entries unused for 600 frames go when the table fills, used ones stay")
	void staleEntriesGoWhenTheTableFills() {
		PreparedTextCache cache = new PreparedTextCache();
		for (int i = 0; i < 6000; i++) {
			cache.admit(key(i, 4, WHITE, 0), 4, WHITE, 0, Integer.valueOf(i));
		}
		for (int frame = 0; frame < 600; frame++) {
			cache.nextFrame();
		}
		// One of them is drawn again; then enough new strings arrive to fill the table.
		assertEquals(Integer.valueOf(7), cache.get(key(7, 4, WHITE, 0), 4, WHITE, 0));
		for (int i = 6000; i < 6200; i++) {
			cache.admit(key(i, 4, WHITE, 0), 4, WHITE, 0, Integer.valueOf(i));
		}
		assertEquals(201, cache.size());
		assertEquals(Integer.valueOf(7), cache.get(key(7, 4, WHITE, 0), 4, WHITE, 0));
		assertNull(cache.get(key(8, 4, WHITE, 0), 4, WHITE, 0));
		assertEquals(Integer.valueOf(6199), cache.get(key(6199, 4, WHITE, 0), 4, WHITE, 0));
	}

	@Test
	@DisplayName("a new atlas epoch drops everything, the same epoch nothing")
	void epochChangeClears() {
		PreparedTextCache cache = new PreparedTextCache();
		cache.observeEpoch(1);
		int generation = cache.generation();
		long key = key(3, 2, WHITE, 0);
		long young = key(4, 2, WHITE, 0);
		cache.admit(key, 2, WHITE, 0, PreparedTextCache.VANILLA);
		cache.put(young, 2, WHITE, 0, PreparedTextCache.VANILLA);
		cache.observeEpoch(1);
		assertEquals(generation, cache.generation());
		assertSame(PreparedTextCache.VANILLA, cache.get(key, 2, WHITE, 0));
		assertSame(PreparedTextCache.VANILLA, cache.get(young, 2, WHITE, 0));
		cache.observeEpoch(2);
		assertNotEquals(generation, cache.generation());
		assertNull(cache.get(key, 2, WHITE, 0));
		assertNull(cache.get(young, 2, WHITE, 0));
		assertEquals(0, cache.size());
		cache.admit(key, 2, WHITE, 0, PreparedTextCache.VANILLA);
		assertSame(PreparedTextCache.VANILLA, cache.get(key, 2, WHITE, 0));
		assertEquals(1, cache.size());
	}

	@Test
	@DisplayName("a string enters the table the second frame it is drawn")
	void repeatedStringIsAdmitted() {
		PreparedTextCache cache = new PreparedTextCache();
		TextGeometry g = TextGeometryTest.read(TextGeometryTest.output(1, 2, 2));
		long key = key(5, 7, WHITE, 0);
		cache.put(key, 7, WHITE, 0, g);
		// Drawn twice in the frame it appeared in: found, and still not in the table.
		assertSame(g, cache.get(key, 7, WHITE, 0));
		assertEquals(0, cache.size());
		assertNull(cache.get(key, 8, WHITE, 0));
		assertNull(cache.get(key, 7, 0, WHITE));
		cache.nextFrame();
		assertSame(g, cache.get(key, 7, WHITE, 0));
		assertEquals(1, cache.size());
		cache.nextFrame();
		assertSame(g, cache.get(key, 7, WHITE, 0));
		assertEquals(1, cache.size());
	}

	@Test
	@DisplayName("strings drawn in one frame only never reach the table")
	void oneFrameStringsStayOut() {
		PreparedTextCache cache = new PreparedTextCache();
		Integer kept = Integer.valueOf(-1);
		long repeated = key(1_000_000, 4, WHITE, 0);
		cache.admit(repeated, 4, WHITE, 0, kept);
		int n = 0;
		for (int frame = 0; frame < 2000; frame++) {
			// Ten lines that are different on every frame, next to one that stays.
			for (int line = 0; line < 10; line++, n++) {
				long key = key(n, 4, WHITE, 0);
				assertNull(cache.get(key, 4, WHITE, 0));
				cache.put(key, 4, WHITE, 0, Integer.valueOf(n));
				// Found again within the frame unless another new line holds its place.
				Object again = cache.get(key, 4, WHITE, 0);
				assertTrue(again == null || again.equals(Integer.valueOf(n)));
			}
			assertSame(kept, cache.get(repeated, 4, WHITE, 0));
			cache.nextFrame();
		}
		assertEquals(1, cache.size());
	}

	@Test
	@DisplayName("more new strings than the nursery holds, drawn in the same order every frame, all get in")
	void nurseryIsBounded() {
		PreparedTextCache cache = new PreparedTextCache();
		int n = PreparedTextCache.NURSERY * 4;
		int admitted = 0;
		// The same strings every frame: each frame the ones still waiting are put again.
		for (int frame = 0; frame < 64 && admitted < n; frame++) {
			admitted = 0;
			for (int i = 0; i < n; i++) {
				long key = key(i, 3, WHITE, 0);
				Object hit = cache.get(key, 3, WHITE, 0);
				if (hit == null) {
					cache.put(key, 3, WHITE, 0, Integer.valueOf(i));
				} else {
					assertEquals(Integer.valueOf(i), hit);
				}
			}
			cache.nextFrame();
			admitted = cache.size();
			assertTrue(admitted <= n);
		}
		assertEquals(n, admitted);
		for (int i = 0; i < n; i++) {
			assertEquals(Integer.valueOf(i), cache.get(key(i, 3, WHITE, 0), 3, WHITE, 0));
		}
	}
}
