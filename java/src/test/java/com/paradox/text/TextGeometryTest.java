package com.paradox.text;

import org.junit.jupiter.api.DisplayName;
import org.junit.jupiter.api.Test;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertTrue;

/** {@link TextGeometry#read} against the output layout of {@code wire} in {@code mc/prepare.rs}. */
class TextGeometryTest {
	/**
	 * A native output buffer written field by field: {@code quads} quads split evenly over
	 * {@code runs} pages, epoch 7, bounds (-1, -2, 30.5, 9), floats {@code i + 0.5} and ints
	 * {@code 0xFF000000 | i} by position.
	 */
	static ByteBuffer output(int runs, int quads, int flags) {
		ByteBuffer b = ByteBuffer.allocate(40 + runs * 8 + quads * 52).order(ByteOrder.LITTLE_ENDIAN);
		b.putInt(0, quads);
		b.putInt(4, runs);
		b.putLong(8, 7L);
		b.putFloat(16, -1.0f);
		b.putFloat(20, -2.0f);
		b.putFloat(24, 30.5f);
		b.putFloat(28, 9.0f);
		b.putInt(32, flags);
		int at = 40;
		for (int r = 0; r < runs; r++, at += 8) {
			b.putInt(at, r);
			b.putInt(at + 4, quads * (r + 1) / runs);
		}
		for (int i = 0; i < quads * TextGeometry.FLOATS; i++, at += 4) {
			b.putFloat(at, i + 0.5f);
		}
		for (int i = 0; i < quads * TextGeometry.INTS; i++, at += 4) {
			b.putInt(at, 0xFF000000 | i);
		}
		return b;
	}

	static TextGeometry read(ByteBuffer b) {
		return TextGeometry.read(b.asIntBuffer(), b.asFloatBuffer());
	}

	@Test
	@DisplayName("runs, quad floats and quad ints come out of their blocks, the header out of its words")
	void readsEveryBlock() {
		ByteBuffer b = output(2, 3, 2 | 4);
		TextGeometry g = read(b);
		assertArrayEquals(new int[] {0, 1, 1, 3}, g.runs);
		assertEquals(3 * TextGeometry.FLOATS, g.floats.length);
		for (int i = 0; i < g.floats.length; i++) {
			assertEquals(i + 0.5f, g.floats[i]);
		}
		assertArrayEquals(new int[] {0xFF000000, 0xFF000001, 0xFF000002, 0xFF000003, 0xFF000004, 0xFF000005}, g.ints);
		assertTrue(g.hasBounds);
		assertFalse(g.volatileText);
		assertEquals(-1.0f, g.left);
		assertEquals(-2.0f, g.top);
		assertEquals(30.5f, g.right);
		assertEquals(9.0f, g.bottom);
		assertEquals(7L, TextGeometry.epochOf(b));
		assertTrue(TextGeometry.uploadsPending(b));
	}

	@Test
	@DisplayName("reading leaves the buffer's position alone and can be repeated")
	void readingDoesNotMoveTheBuffer() {
		ByteBuffer b = output(1, 2, 2);
		TextGeometry first = read(b);
		assertEquals(0, b.position());
		TextGeometry second = read(b);
		assertArrayEquals(first.floats, second.floats);
		assertArrayEquals(first.ints, second.ints);
		assertArrayEquals(new int[] {0, 2}, second.runs);
		assertFalse(TextGeometry.uploadsPending(b));
	}

	@Test
	@DisplayName("a string without quads shares its empty arrays")
	void emptyStringAllocatesNoArrays() {
		TextGeometry g = read(output(0, 0, 1));
		TextGeometry h = read(output(0, 0, 0));
		assertEquals(0, g.floats.length);
		assertEquals(0, g.ints.length);
		assertEquals(0, g.runs.length);
		assertSame(g.floats, h.floats);
		assertSame(g.ints, h.ints);
		assertSame(g.runs, h.runs);
		assertTrue(g.volatileText);
		assertFalse(g.hasBounds);
		assertFalse(h.volatileText);
	}
}
