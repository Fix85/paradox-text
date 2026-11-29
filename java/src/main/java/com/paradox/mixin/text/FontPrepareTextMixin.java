package com.paradox.mixin.text;

import com.paradox.text.ParadoxTextEngine;
import net.minecraft.client.gui.Font;
import net.minecraft.util.FormattedCharSequence;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

/**
 * Routes {@code Font.prepareText}, the one place every drawn string goes through (GUI, HUD, chat,
 * tab list, tooltips, name tags, signs, text displays), to {@link ParadoxTextEngine}. When it
 * declines, vanilla prepares the string and its cost is recorded for the comparison report.
 *
 * <p>{@code includeEmpty} calls are hit tests (hover and click detection on chat components):
 * they need vanilla's per-glyph styled areas and stay vanilla.
 */
@Mixin(Font.class)
public abstract class FontPrepareTextMixin {
	@Unique
	private static long paradox$vanillaStart;

	@Inject(method = "prepareText(Lnet/minecraft/util/FormattedCharSequence;FFIZZI)Lnet/minecraft/client/gui/Font$PreparedText;",
			at = @At("HEAD"), cancellable = true, require = 0)
	private void paradox$prepare(FormattedCharSequence text, float x, float y, int color, boolean dropShadow,
			boolean includeEmpty, int backgroundColor, CallbackInfoReturnable<Font.PreparedText> cir) {
		if (!includeEmpty) {
			Font.PreparedText prepared = ParadoxTextEngine.get()
					.prepare((Font) (Object) this, text, x, y, color, dropShadow, backgroundColor);
			if (prepared != null) {
				cir.setReturnValue(prepared);
				return;
			}
		}
		if (ParadoxTextEngine.timing) {
			paradox$vanillaStart = System.nanoTime();
		}
	}

	@Inject(method = "prepareText(Lnet/minecraft/util/FormattedCharSequence;FFIZZI)Lnet/minecraft/client/gui/Font$PreparedText;",
			at = @At("RETURN"), require = 0)
	private void paradox$timeVanilla(FormattedCharSequence text, float x, float y, int color, boolean dropShadow,
			boolean includeEmpty, int backgroundColor, CallbackInfoReturnable<Font.PreparedText> cir) {
		long start = paradox$vanillaStart;
		if (start != 0) {
			paradox$vanillaStart = 0;
			ParadoxTextEngine.get().recordVanilla(System.nanoTime() - start);
		}
	}
}
