package com.paradox.mixin.text;

import com.paradox.text.ParadoxTextEngine;
import net.minecraft.client.DeltaTracker;
import net.minecraft.client.renderer.GameRenderer;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * Frame boundaries for {@link ParadoxTextEngine}: an atlas that filled up during the last frame
 * is cleared at the start, before any string of this frame refers to it; the end closes the
 * span in which text put in visual order is taken to be drawn this frame.
 */
@Mixin(GameRenderer.class)
public abstract class GameRendererTextFrameMixin {
	@Inject(method = "render(Lnet/minecraft/client/DeltaTracker;Z)V", at = @At("HEAD"))
	private void paradox$textFrame(DeltaTracker tickCounter, boolean tick, CallbackInfo ci) {
		ParadoxTextEngine.get().beginFrame();
	}

	@Inject(method = "render(Lnet/minecraft/client/DeltaTracker;Z)V", at = @At("RETURN"))
	private void paradox$textFrameEnd(DeltaTracker tickCounter, boolean tick, CallbackInfo ci) {
		ParadoxTextEngine.get().endFrame();
	}
}
