package com.paradox.text;

import com.mojang.blaze3d.platform.NativeImage;
import com.mojang.blaze3d.textures.GpuTexture;

/**
 * What paradox-text needs from the game that embeds it. Install one with
 * {@link ParadoxText#install} before the first frame; without a host, text stays vanilla.
 *
 * <p>Two things differ between hosts: where the native code comes from (a library of its own, or
 * the JNI symbols linked into a library the host already loads) and how a texture rectangle is
 * written, which moves between Minecraft versions.
 */
public interface ParadoxTextHost {
	/**
	 * Makes the {@code Java_com_paradox_text_ParadoxTextNative_*} symbols callable: loads
	 * {@code libparadox_text}, or answers whether the host's own library (which links
	 * {@code paradox-text-jni}) is loaded. Called once; {@code false} leaves all text to vanilla.
	 */
	boolean loadNatives();

	/**
	 * Copies the rectangle {@code (x, y, w, h)} of {@code pixels} into the same rectangle of
	 * {@code texture}. Both are {@link ParadoxTextAtlas#SIDE} pixels square, RGBA.
	 */
	void upload(GpuTexture texture, NativeImage pixels, int x, int y, int w, int h);
}
