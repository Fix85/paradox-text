package com.paradox.text;

import org.junit.jupiter.api.DisplayName;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertSame;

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
		cache.put(key, 5, WHITE, 0, g);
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
		cache.put(key, 5, WHITE, 0, a);
		cache.put(key, 6, WHITE, 0, PreparedTextCache.VANILLA);
		cache.put(key, 5, 0, WHITE, b);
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
			cache.put(key(i, i & 63, i, ~i), i & 63, i, ~i, Integer.valueOf(i));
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
			cache.put(key(i, 4, WHITE, 0), 4, WHITE, 0, Integer.valueOf(i));
		}
		for (int frame = 0; frame < 600; frame++) {
			cache.nextFrame();
		}
		// One of them is drawn again; then enough new strings arrive to fill the table.
		assertEquals(Integer.valueOf(7), cache.get(key(7, 4, WHITE, 0), 4, WHITE, 0));
		for (int i = 6000; i < 6200; i++) {
			cache.put(key(i, 4, WHITE, 0), 4, WHITE, 0, Integer.valueOf(i));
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
		long key = key(3, 2, WHITE, 0);
		cache.put(key, 2, WHITE, 0, PreparedTextCache.VANILLA);
		cache.observeEpoch(1);
		assertSame(PreparedTextCache.VANILLA, cache.get(key, 2, WHITE, 0));
		cache.observeEpoch(2);
		assertNull(cache.get(key, 2, WHITE, 0));
		assertEquals(0, cache.size());
		cache.put(key, 2, WHITE, 0, PreparedTextCache.VANILLA);
		assertSame(PreparedTextCache.VANILLA, cache.get(key, 2, WHITE, 0));
		assertEquals(1, cache.size());
	}
}
