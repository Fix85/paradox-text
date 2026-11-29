package com.paradox.mixin.text;

import com.paradox.text.ParadoxTextEngine;
import com.paradox.text.TextMeasureCache;
import net.minecraft.client.gui.Font;
import net.minecraft.network.chat.FormattedText;
import net.minecraft.util.FormattedCharSequence;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

import java.util.List;

/**
 * {@code Font.width} and {@code Font.split} from {@link TextMeasureCache} when the same text was
 * measured before; otherwise vanilla measures and its result is kept. The tab list, scoreboard
 * and chat measure the same names every frame.
 */
@Mixin(Font.class)
public abstract class FontMeasureMixin {
	@Unique
	private long paradox$widthKey;
	@Unique
	private int paradox$widthLength;
	@Unique
	private long paradox$splitKey;
	@Unique
	private int paradox$splitLength;

	@Unique
	private void paradox$width(long key, CallbackInfoReturnable<Integer> cir, TextMeasureCache m) {
		paradox$widthKey = 0;
		if (key == 0) {
			return;
		}
		int length = m.length();
		int w = m.width(key, length);
		if (w >= 0) {
			cir.setReturnValue(w);
			return;
		}
		paradox$widthKey = key;
		paradox$widthLength = length;
	}

	@Unique
	private void paradox$keepWidth(CallbackInfoReturnable<Integer> cir) {
		long key = paradox$widthKey;
		if (key == 0) {
			return;
		}
		paradox$widthKey = 0;
		TextMeasureCache m = ParadoxTextEngine.get().measures((Font) (Object) this);
		if (m != null && cir.getReturnValue() >= 0) {
			m.putWidth(key, paradox$widthLength, cir.getReturnValue());
		}
	}

	@Inject(method = "width(Ljava/lang/String;)I", at = @At("HEAD"), cancellable = true, require = 0)
	private void paradox$widthString(String s, CallbackInfoReturnable<Integer> cir) {
		TextMeasureCache m = ParadoxTextEngine.get().measures((Font) (Object) this);
		if (m != null && s != null) {
			paradox$width(m.key(s), cir, m);
		}
	}

	@Inject(method = "width(Lnet/minecraft/network/chat/FormattedText;)I", at = @At("HEAD"), cancellable = true, require = 0)
	private void paradox$widthText(FormattedText t, CallbackInfoReturnable<Integer> cir) {
		TextMeasureCache m = ParadoxTextEngine.get().measures((Font) (Object) this);
		if (m != null && t != null) {
			paradox$width(m.key(t), cir, m);
		}
	}

	@Inject(method = "width(Lnet/minecraft/util/FormattedCharSequence;)I", at = @At("HEAD"), cancellable = true, require = 0)
	private void paradox$widthSequence(FormattedCharSequence t, CallbackInfoReturnable<Integer> cir) {
		TextMeasureCache m = ParadoxTextEngine.get().measures((Font) (Object) this);
		if (m != null && t != null) {
			paradox$width(m.key(t), cir, m);
		}
	}

	@Inject(method = {"width(Ljava/lang/String;)I", "width(Lnet/minecraft/network/chat/FormattedText;)I",
			"width(Lnet/minecraft/util/FormattedCharSequence;)I"}, at = @At("RETURN"), require = 0)
	private void paradox$keep(CallbackInfoReturnable<Integer> cir) {
		paradox$keepWidth(cir);
	}

	@Inject(method = "split", at = @At("HEAD"), cancellable = true, require = 0)
	private void paradox$split(FormattedText t, int maxWidth, CallbackInfoReturnable<List<FormattedCharSequence>> cir) {
		paradox$splitKey = 0;
		TextMeasureCache m = ParadoxTextEngine.get().measures((Font) (Object) this);
		if (m == null || t == null) {
			return;
		}
		long key = m.key(t);
		if (key == 0) {
			return;
		}
		int length = m.length();
		List<FormattedCharSequence> hit = m.split(key, length, maxWidth);
		if (hit != null) {
			cir.setReturnValue(hit);
			return;
		}
		paradox$splitKey = key;
		paradox$splitLength = length;
	}

	@Inject(method = "split", at = @At("RETURN"), require = 0)
	private void paradox$keepSplit(FormattedText t, int maxWidth, CallbackInfoReturnable<List<FormattedCharSequence>> cir) {
		long key = paradox$splitKey;
		if (key == 0) {
			return;
		}
		paradox$splitKey = 0;
		TextMeasureCache m = ParadoxTextEngine.get().measures((Font) (Object) this);
		if (m != null && cir.getReturnValue() != null) {
			m.putSplit(key, paradox$splitLength, maxWidth, cir.getReturnValue());
		}
	}
}
