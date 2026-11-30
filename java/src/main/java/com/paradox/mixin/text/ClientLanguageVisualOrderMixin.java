package com.paradox.mixin.text;

import com.paradox.text.ParadoxTextEngine;
import com.paradox.text.TextMeasureCache;
import net.minecraft.client.resources.language.ClientLanguage;
import net.minecraft.network.chat.FormattedText;
import net.minecraft.util.FormattedCharSequence;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

/**
 * {@code Language.getVisualOrder} from {@link TextMeasureCache} for text that repeats while a
 * frame is drawn.
 *
 * <p>Every {@code String} that is drawn, and every component that is built again each frame (a
 * line of the debug screen, a name in the tab list), goes through vanilla's bidi pass on its way
 * to {@code Font.prepareText} and comes out as a new sequence each time. Handing out the
 * sequence vanilla made for the same text the frame before skips that pass, and gives
 * {@code Font.prepareText} an object it has already prepared.
 *
 * <p>The sequence is vanilla's own result, kept only for a text with the same code points and
 * equal styles. Text reordered outside a frame is left alone; see
 * {@link ParadoxTextEngine#visuals}.
 */
@Mixin(ClientLanguage.class)
public abstract class ClientLanguageVisualOrderMixin {
	@Inject(method = "getVisualOrder(Lnet/minecraft/network/chat/FormattedText;)Lnet/minecraft/util/FormattedCharSequence;",
			at = @At("HEAD"), cancellable = true, require = 0)
	private void paradox$visualOrder(FormattedText text, CallbackInfoReturnable<FormattedCharSequence> cir) {
		TextMeasureCache m = ParadoxTextEngine.get().visuals(this);
		if (m == null || text == null) {
			return;
		}
		FormattedCharSequence kept = m.visual(text);
		if (kept != null) {
			cir.setReturnValue(kept);
		}
	}

	@Inject(method = "getVisualOrder(Lnet/minecraft/network/chat/FormattedText;)Lnet/minecraft/util/FormattedCharSequence;",
			at = @At("RETURN"), cancellable = true, require = 0)
	private void paradox$keepVisualOrder(FormattedText text, CallbackInfoReturnable<FormattedCharSequence> cir) {
		TextMeasureCache m = ParadoxTextEngine.get().visuals(this);
		if (m == null) {
			return;
		}
		FormattedCharSequence kept = m.keepVisual(cir.getReturnValue());
		if (kept != null) {
			cir.setReturnValue(kept);
		}
	}
}
