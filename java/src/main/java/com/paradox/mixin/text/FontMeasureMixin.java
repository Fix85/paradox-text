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
 * measured before; otherwise vanilla measures and its result is kept. The debug screen, the tab
 * list, the scoreboard and chat measure the same text every frame.
 *
 * <p>A plain string (every line of the debug screen, twice a frame) is looked up by the string
 * itself, and a line {@code Font.split} handed out carries its width: neither is walked.
 */
@Mixin(Font.class)
public abstract class FontMeasureMixin {
	/** Content key of the text vanilla is measuring, or 0. */
	@Unique
	private long paradox$widthKey;
	@Unique
	private int paradox$widthLength;
	/** The plain string or handed-out sequence vanilla is measuring, when it has no content key. */
	@Unique
	private Object paradox$widthTarget;
	@Unique
	private long paradox$splitKey;
	@Unique
	private int paradox$splitLength;

	@Unique
	private void paradox$width(long key, CallbackInfoReturnable<Integer> cir, TextMeasureCache m) {
		paradox$widthKey = 0;
		paradox$widthTarget = null;
		if (key == 0) {
			return;
		}
		int length = m.length();
		Integer w = m.width(key, length);
		if (w != null) {
			cir.setReturnValue(w);
			return;
		}
		paradox$widthKey = key;
		paradox$widthLength = length;
	}

	@Unique
	private void paradox$widthPlain(String s, CallbackInfoReturnable<Integer> cir, TextMeasureCache m) {
		paradox$widthKey = 0;
		Integer w = m.plainWidth(s);
		if (w != null) {
			paradox$widthTarget = null;
			cir.setReturnValue(w);
			return;
		}
		paradox$widthTarget = s;
	}

	@Unique
	private void paradox$keepWidth(CallbackInfoReturnable<Integer> cir) {
		long key = paradox$widthKey;
		Object target = paradox$widthTarget;
		if (key == 0 && target == null) {
			return;
		}
		paradox$widthKey = 0;
		paradox$widthTarget = null;
		TextMeasureCache m = ParadoxTextEngine.get().measures((Font) (Object) this);
		if (m == null) {
			return;
		}
		int width = cir.getReturnValue();
		if (target != null) {
			m.putTargetWidth(target, width);
		} else {
			m.putWidth(key, paradox$widthLength, width);
		}
	}

	@Inject(method = "width(Ljava/lang/String;)I", at = @At("HEAD"), cancellable = true, require = 0)
	private void paradox$widthString(String s, CallbackInfoReturnable<Integer> cir) {
		TextMeasureCache m = ParadoxTextEngine.get().measures((Font) (Object) this);
		if (m != null && s != null) {
			paradox$widthPlain(s, cir, m);
		}
	}

	@Inject(method = "width(Lnet/minecraft/network/chat/FormattedText;)I", at = @At("HEAD"), cancellable = true, require = 0)
	private void paradox$widthText(FormattedText t, CallbackInfoReturnable<Integer> cir) {
		TextMeasureCache m = ParadoxTextEngine.get().measures((Font) (Object) this);
		if (m == null || t == null) {
			return;
		}
		// One unstyled piece of text measures like the string it holds.
		String plain = m.plain(t);
		if (plain != null) {
			paradox$widthPlain(plain, cir, m);
		} else {
			paradox$width(m.styledKey(), cir, m);
		}
	}

	@Inject(method = "width(Lnet/minecraft/util/FormattedCharSequence;)I", at = @At("HEAD"), cancellable = true, require = 0)
	private void paradox$widthSequence(FormattedCharSequence t, CallbackInfoReturnable<Integer> cir) {
		TextMeasureCache m = ParadoxTextEngine.get().measures((Font) (Object) this);
		if (m == null || t == null) {
			return;
		}
		if (!m.handedOut(t)) {
			paradox$width(m.key(t), cir, m);
			return;
		}
		paradox$widthKey = 0;
		Integer w = m.sequenceWidth(t);
		if (w != null) {
			paradox$widthTarget = null;
			cir.setReturnValue(w);
			return;
		}
		paradox$widthTarget = t;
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

	/**
	 * Keeps vanilla's lines, and returns them as the sequences the cache hands out from now on:
	 * a caller that keeps its lines (a tooltip, a label) then draws from those every frame.
	 */
	@Inject(method = "split", at = @At("RETURN"), cancellable = true, require = 0)
	private void paradox$keepSplit(FormattedText t, int maxWidth, CallbackInfoReturnable<List<FormattedCharSequence>> cir) {
		long key = paradox$splitKey;
		if (key == 0) {
			return;
		}
		paradox$splitKey = 0;
		TextMeasureCache m = ParadoxTextEngine.get().measures((Font) (Object) this);
		List<FormattedCharSequence> lines = cir.getReturnValue();
		if (m != null && lines != null) {
			cir.setReturnValue(m.putSplit(key, paradox$splitLength, maxWidth, lines));
		}
	}
}
