package com.paradox.text;

import java.nio.ByteBuffer;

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

	/** Reads the output of {@link ParadoxTextNative#prepare} (little endian). */
	static TextGeometry read(ByteBuffer b) {
		int quadCount = b.getInt(0);
		int runCount = b.getInt(4);
		float l = b.getFloat(16), t = b.getFloat(20), r = b.getFloat(24), bt = b.getFloat(28);
		int flags = b.getInt(32);
		int off = 40;
		int[] runs = new int[runCount * 2];
		b.position(off);
		b.asIntBuffer().get(runs);
		off += runCount * 8;
		float[] f = new float[quadCount * FLOATS];
		b.position(off);
		b.asFloatBuffer().get(f);
		off += f.length * 4;
		int[] n = new int[quadCount * INTS];
		b.position(off);
		b.asIntBuffer().get(n);
		b.position(0);
		return new TextGeometry(f, n, runs, (flags & 2) != 0, l, t, r, bt, (flags & 1) != 0);
	}

	static long epochOf(ByteBuffer b) {
		return (b.getInt(8) & 0xFFFFFFFFL) | ((long) b.getInt(12) << 32);
	}

	static boolean uploadsPending(ByteBuffer b) {
		return (b.getInt(32) & 4) != 0;
	}
}
