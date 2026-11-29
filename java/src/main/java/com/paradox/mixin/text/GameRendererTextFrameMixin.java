package com.paradox.mixin.text;

import com.paradox.text.ParadoxTextEngine;
import net.minecraft.client.DeltaTracker;
import net.minecraft.client.renderer.GameRenderer;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/**
 * Frame boundary for {@link ParadoxTextEngine}: an atlas that filled up during the last frame is
 * cleared here, before any string of this frame refers to it.
 */
@Mixin(GameRenderer.class)
public abstract class GameRendererTextFrameMixin {
	@Inject(method = "render(Lnet/minecraft/client/DeltaTracker;Z)V", at = @At("HEAD"))
	private void paradox$textFrame(DeltaTracker tickCounter, boolean tick, CallbackInfo ci) {
		ParadoxTextEngine.get().beginFrame();
	}
}
