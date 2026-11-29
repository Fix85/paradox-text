package com.paradox.mixin.text;

import com.paradox.text.ObfuscatedGlyphs;
import net.minecraft.client.gui.font.FontSet;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.ModifyArg;

/**
 * {@code §k} picks its random glyph from the first {@link ObfuscatedGlyphs#CAP} of a width
 * instead of all of them, so the glyph atlas stops growing mid-frame; see {@link ObfuscatedGlyphs}.
 *
 * <p>{@code getRandomGlyph(RandomSource, int)} calls {@code nextInt(list.size())} once, the same
 * in 1.21.11, 26.2 and 26.3; only that bound changes.
 */
@Mixin(FontSet.class)
public abstract class FontSetRandomGlyphMixin {
	@ModifyArg(
			method = "getRandomGlyph",
			at = @At(value = "INVOKE", target = "Lnet/minecraft/util/RandomSource;nextInt(I)I"),
			require = 0
	)
	private int paradox$capRandomGlyph(int count) {
		return ObfuscatedGlyphs.bound(count);
	}
}
