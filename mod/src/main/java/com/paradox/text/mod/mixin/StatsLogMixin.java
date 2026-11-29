package com.paradox.text.mod.mixin;

import com.paradox.text.ParadoxTextEngine;
import com.paradox.text.mod.ParadoxTextMod;
import net.minecraft.client.DeltaTracker;
import net.minecraft.client.renderer.GameRenderer;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

import java.util.Arrays;

/** With {@code stats=true}: one line of counters every ten seconds, paradox-text against vanilla. */
@Mixin(GameRenderer.class)
public abstract class StatsLogMixin {
	@Unique
	private static long paradoxText$next;

	@Inject(method = "render(Lnet/minecraft/client/DeltaTracker;Z)V", at = @At("TAIL"))
	private void paradoxText$stats(DeltaTracker tickCounter, boolean tick, CallbackInfo ci) {
		if (!ParadoxTextEngine.timing) {
			return;
		}
		long now = System.nanoTime();
		if (paradoxText$next == 0) {
			paradoxText$next = now + 10_000_000_000L;
			return;
		}
		if (now < paradoxText$next) {
			return;
		}
		paradoxText$next = now + 10_000_000_000L;
		ParadoxTextEngine engine = ParadoxTextEngine.get();
		ParadoxTextMod.LOG.info("{} | native {}", engine.takeStats(), Arrays.toString(engine.nativeStats()));
	}
}
