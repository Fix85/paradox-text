package com.paradox.mixin.text;

import com.paradox.text.ParadoxFontSync;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.font.FontManager;
import net.minecraft.client.gui.font.FontOption;
import net.minecraft.server.packs.resources.PreparableReloadListener;
import net.minecraft.server.packs.resources.ResourceManager;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executor;

/**
 * Mirrors every resource-pack font reload (`F3+T`, initial pack load, server pack push,
 * and `Force Unicode Font` toggle) into {@link com.paradox.text.ParadoxFontSync}.
 */
@Mixin(FontManager.class)
public abstract class FontManagerPackSyncMixin {
	@Shadow
	private static Set<FontOption> getFontOptions(net.minecraft.client.Options options) {
		throw new AssertionError();
	}

	@Unique
	private ResourceManager paradox$lastResourceManager;

	@Inject(method = "reload", at = @At("HEAD"))
	private void paradox$captureResourceManager(
			PreparableReloadListener.SharedState state,
			Executor prepareExecutor,
			PreparableReloadListener.PreparationBarrier barrier,
			Executor applyExecutor,
			CallbackInfoReturnable<CompletableFuture<Void>> cir) {
		this.paradox$lastResourceManager = state.resourceManager();
	}

	@Inject(method = "apply", at = @At("TAIL"))
	private void paradox$syncAfterApply(CallbackInfo ci) {
		if (this.paradox$lastResourceManager == null) {
			return;
		}
		Minecraft mc = Minecraft.getInstance();
		if (mc == null || mc.options == null) {
			return;
		}
		Set<FontOption> opts = getFontOptions(mc.options);
		ParadoxFontSync.reload(
				this.paradox$lastResourceManager,
				opts.contains(FontOption.UNIFORM),
				opts.contains(FontOption.JAPANESE_VARIANTS));
	}

	@Inject(method = "updateOptions", at = @At("TAIL"))
	private void paradox$syncAfterOptionsChange(net.minecraft.client.Options options, CallbackInfo ci) {
		if (this.paradox$lastResourceManager == null) {
			return;
		}
		Set<FontOption> opts = getFontOptions(options);
		ParadoxFontSync.reload(
				this.paradox$lastResourceManager,
				opts.contains(FontOption.UNIFORM),
				opts.contains(FontOption.JAPANESE_VARIANTS));
	}
}
