package com.paradox.text;

import java.nio.ByteBuffer;
import java.nio.FloatBuffer;
import java.nio.IntBuffer;

/**
 * A prepared string, immutable and position-free: the quads {@code paradox-text} produced at
 * origin (0, 0), grouped into page runs. {@link ParadoxPreparedText} places it at the origin a
 * {@code prepareText} call asked for, so the same geometry serves every frame and every position.
 *
 * <p>Per quad (see {@code paradox-text/src/mc/prepare.rs}, {@code Quad} and {@code wire}): eleven
 * floats {@code a0..a5, u0, v0, u1, v1, z} in {@link #floats} and two ints {@code argb, flags} in
 * {@link #ints}, copied in bulk from the native output.
 */
final class TextGeometry {
	static final int FLOATS = 11;
	static final int INTS = 2;
	static final int F_ITALIC = 1;
	static final int F_EXTRA = 2;
	static final int F_EFFECT = 4;

	/** The output header in four-byte words; runs and quads follow it. */
	private static final int HEADER_WORDS = 10;
	/** Shared by every string without quads (spaces, empty lines). */
	private static final float[] NO_FLOATS = new float[0];
	private static final int[] NO_INTS = new int[0];

	final float[] floats;
	final int[] ints;
	/** {@code page, end} pairs. */
	final int[] runs;
	final boolean hasBounds;
	final float left, top, right, bottom;
	final boolean volatileText;
	final int bytes;

	private TextGeometry(float[] floats, int[] ints, int[] runs, boolean hasBounds,
			float l, float t, float r, float b, boolean volatileText) {
		this.floats = floats;
		this.ints = ints;
		this.runs = runs;
		this.hasBounds = hasBounds;
		this.left = l;
		this.top = t;
		this.right = r;
		this.bottom = b;
		this.volatileText = volatileText;
		this.bytes = floats.length * 4 + ints.length * 4 + runs.length * 4 + 64;
	}

	/**
	 * Reads the output of {@link ParadoxTextNative#prepare} through two little-endian views of the
	 * whole output buffer. The caller makes them once per buffer: every field is a four-byte word,
	 * so runs and quads are three bulk copies out of views that already exist, and reading a
	 * string allocates only what the geometry keeps.
	 */
	static TextGeometry read(IntBuffer ints, FloatBuffer floats) {
		int quadCount = ints.get(0);
		int runCount = ints.get(1);
		float l = floats.get(4), t = floats.get(5), r = floats.get(6), bt = floats.get(7);
		int flags = ints.get(8);
		int at = HEADER_WORDS;
		int[] runs = runCount == 0 ? NO_INTS : new int[runCount * 2];
		ints.get(at, runs, 0, runs.length);
		at += runs.length;
		float[] f = quadCount == 0 ? NO_FLOATS : new float[quadCount * FLOATS];
		floats.get(at, f, 0, f.length);
		at += f.length;
		int[] n = quadCount == 0 ? NO_INTS : new int[quadCount * INTS];
		ints.get(at, n, 0, n.length);
		return new TextGeometry(f, n, runs, (flags & 2) != 0, l, t, r, bt, (flags & 1) != 0);
	}

	static long epochOf(ByteBuffer b) {
		return (b.getInt(8) & 0xFFFFFFFFL) | ((long) b.getInt(12) << 32);
	}

	static boolean uploadsPending(ByteBuffer b) {
		return (b.getInt(32) & 4) != 0;
	}
}
