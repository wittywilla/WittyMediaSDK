package com.wittywilla.shell;

import android.app.Activity;
import android.app.UiModeManager;
import android.content.Context;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Rect;
import android.icu.text.BreakIterator;
import android.os.Build;
import android.text.Editable;
import android.text.InputType;
import android.text.Selection;
import android.text.SpannableStringBuilder;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.widget.FrameLayout;

/**
 * What the keyboard on the screen types into. A NativeActivity hears only keys, and most languages aren't typed with
 * keys: this view, which nobody sees, is the editor the keyboard needs. It holds what the field holds, and tells Rust
 * (witty-shell's {@code typing.rs}) after every change how many letters went from the end and which came, words still
 * being composed too. Fields are typed in at their end only, so the cursor is always there.
 *
 * Rust calls the static methods on its own thread, and gives {@link #heard} its body itself. A real keyboard, a remote
 * and a controller don't come here: their keys go to the window's own queue.
 */
public final class Typing extends View {
    private static final int TYPED = 0;
    private static final int ENTER = 1;
    private static final int COVERED = 2;
    /** The most letters one change takes away beyond those this knows of. */
    private static final int MOST = 1000;

    /** The one of the running activity. Used on the interface thread only, as everything below. */
    private static Typing here;
    /** How many changes were told, ever. Rust says the last it knew of, so that it never undoes a newer one. */
    private static long told;

    private final SpannableStringBuilder text = new SpannableStringBuilder();
    private String sent = "";
    private long session;
    private boolean on;
    private boolean show;
    private int keyboard;
    private int enter;

    /** What happened: {@link #TYPED} (count letters went, then words came), {@link #ENTER}, {@link #COVERED} (count pixels). */
    private static native void heard(int what, long session, long serial, int count, String words);

    private Typing(Activity activity) {
        super(activity);
        setFocusable(false);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        setImportantForAutofill(IMPORTANT_FOR_AUTOFILL_NO);
        setDefaultFocusHighlightEnabled(false);
    }

    /**
     * Types into a field that holds {@code words}. With {@code seen} not under 0 it is the same field as before, whose
     * words changed by themselves: that is left out when something was typed that Rust hadn't heard of.
     */
    public static void begin(Activity activity, long session, long seen, int keyboard, int enter, String words) {
        activity.runOnUiThread(() -> {
            if (seen >= 0 && seen != told) return;
            Typing typing = of(activity);
            typing.session = session;
            typing.keyboard = keyboard;
            typing.enter = enter;
            typing.on = true;
            typing.text.clearSpans();
            typing.text.replace(0, typing.text.length(), words);
            Selection.setSelection(typing.text, typing.text.length());
            typing.sent = words;
            typing.setFocusable(true);
            typing.setFocusableInTouchMode(true);
            typing.requestFocus();
            typing.system().restartInput(typing);
            if (seen < 0) typing.bring();
        });
    }

    /** Brings the keyboard back for the same field, after the person put it away. */
    public static void show(Activity activity) {
        activity.runOnUiThread(() -> {
            if (here != null && here.on) here.bring();
        });
    }

    public static void end(Activity activity) {
        activity.runOnUiThread(() -> {
            if (here == null || !here.on) return;
            here.on = false;
            here.show = false;
            here.system().hideSoftInputFromWindow(here.getWindowToken(), 0);
            // With the field gone the keyboard is let go of too, or it keeps what a keyboard on the desk types next.
            here.system().restartInput(here);
            here.setFocusable(false);
        });
    }

    private static Typing of(Activity activity) {
        if (here != null && here.getContext() == activity) return here;
        here = new Typing(activity);
        activity.addContentView(here, new FrameLayout.LayoutParams(1, 1));
        // The room the keyboard takes is only told to a window that would make room for it.
        activity.getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
        View all = activity.getWindow().getDecorView();
        all.setOnApplyWindowInsetsListener((view, insets) -> {
            heard(COVERED, 0, 0, keyboardIn(view, insets), "");
            return view.onApplyWindowInsets(insets);
        });
        all.requestApplyInsets();
        return here;
    }

    /** How many pixels of the window's foot the keyboard covers. */
    @SuppressWarnings("deprecation")
    private static int keyboardIn(View window, WindowInsets insets) {
        if (Build.VERSION.SDK_INT >= 30) {
            int covered = insets.getInsets(WindowInsets.Type.ime()).bottom;
            // A television's keyboard floats over the picture and says it takes no room: it has about the lower half.
            if (covered == 0 && insets.isVisible(WindowInsets.Type.ime()) && television(window.getContext())) {
                return window.getHeight() / 2;
            }
            return covered;
        }
        int bottom = insets.getSystemWindowInsetBottom();
        return bottom > insets.getStableInsetBottom() ? bottom : 0;
    }

    private static boolean television(Context context) {
        return context.getPackageManager().hasSystemFeature(PackageManager.FEATURE_LEANBACK);
    }

    private InputMethodManager system() {
        return (InputMethodManager) getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
    }

    /** Shows the keyboard, once the window can have one. */
    private void bring() {
        show = true;
        post(() -> {
            if (!show || !on || !hasWindowFocus()) return;
            requestFocus();
            show = !system().showSoftInput(this, 0);
        });
    }

    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused && show) bring();
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return on;
    }

    @Override
    protected void onFocusChanged(boolean gained, int direction, Rect from) {
        super.onFocusChanged(gained, direction, from);
        if (gained && show) bring();
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo about) {
        if (!on) return null;
        about.inputType = kind();
        about.imeOptions = key() | EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
        // Only ordinary words are for the keyboard to learn from.
        if (keyboard != 1) about.imeOptions |= EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        about.initialSelStart = text.length();
        about.initialSelEnd = text.length();
        if (Build.VERSION.SDK_INT >= 30) about.setInitialSurroundingText(text);
        return new Line(session);
    }

    /** In the order of witty-scene's {@code Keyboard}. */
    private int kind() {
        switch (keyboard) {
            case 1: return InputType.TYPE_CLASS_TEXT;
            case 2: return InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD;
            case 3: return InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_DECIMAL | InputType.TYPE_NUMBER_FLAG_SIGNED;
            case 4: return InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_VARIATION_PASSWORD;
            case 5: return InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI;
            case 6: return InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS;
            default: return InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        }
    }

    /** In the order of witty-scene's {@code Enter}. */
    private int key() {
        switch (enter) {
            case 1: return EditorInfo.IME_ACTION_NEXT;
            case 2: return EditorInfo.IME_ACTION_GO;
            case 3: return EditorInfo.IME_ACTION_SEARCH;
            case 4: return EditorInfo.IME_ACTION_SEND;
            default: return EditorInfo.IME_ACTION_DONE;
        }
    }

    private boolean isTv() {
        UiModeManager mode = (UiModeManager) getContext().getSystemService(Context.UI_MODE_SERVICE);
        return mode.getCurrentModeType() == Configuration.UI_MODE_TYPE_TELEVISION;
    }

    /** What the keyboard talks to. One is made for each field, and one of a field that was left does nothing. */
    private final class Line extends BaseInputConnection {
        private final long mine;
        private int batches;

        Line(long session) {
            super(Typing.this, true);
            mine = session;
        }

        @Override
        public Editable getEditable() {
            return text;
        }

        private boolean gone() {
            return !on || mine != session;
        }

        /** Tells what is different at the end from what was told last, and keeps the cursor there. */
        private void changed() {
            if (batches > 0 || gone()) return;
            String now = text.toString();
            int same = 0;
            int most = Math.min(now.length(), sent.length());
            while (same < most && now.charAt(same) == sent.charAt(same)) same++;
            // Never half of a letter that is two chars.
            if (same > 0 && Character.isHighSurrogate(now.charAt(same - 1))) same--;
            int went = sent.codePointCount(same, sent.length());
            if (went > 0 || same < now.length()) {
                sent = now;
                heard(TYPED, session, ++told, went, now.substring(same));
            }
            int end = text.length();
            if (Selection.getSelectionStart(text) != end || Selection.getSelectionEnd(text) != end) {
                Selection.setSelection(text, end);
            }
            system().updateSelection(Typing.this, end, end, getComposingSpanStart(text), getComposingSpanEnd(text));
        }

        /** Takes letters away that the field may have and this doesn't know of. */
        private void takeUnknown(int count) {
            if (count > 0) heard(TYPED, session, ++told, Math.min(count, MOST), "");
        }

        @Override
        public boolean beginBatchEdit() {
            batches++;
            return true;
        }

        @Override
        public boolean endBatchEdit() {
            if (batches > 0) batches--;
            changed();
            return batches > 0;
        }

        @Override
        public boolean commitText(CharSequence words, int cursor) {
            if (gone()) return false;
            String all = words.toString();
            boolean entered = all.endsWith("\n");
            // A field is one line.
            CharSequence line = all.indexOf('\n') < 0 ? words : all.trim().replaceAll("\\s*\\n\\s*", " ");
            boolean done = super.commitText(line, 1);
            changed();
            if (entered) heard(ENTER, session, told, 0, "");
            return done;
        }

        @Override
        public boolean setComposingText(CharSequence words, int cursor) {
            if (gone()) return false;
            boolean done = super.setComposingText(words, 1);
            changed();
            return done;
        }

        @Override
        public boolean finishComposingText() {
            if (gone()) return false;
            boolean done = super.finishComposingText();
            changed();
            return done;
        }

        @Override
        public boolean deleteSurroundingText(int before, int after) {
            if (gone()) return false;
            int more = getComposingSpanStart(text) < 0 ? before - text.length() : 0;
            boolean done = super.deleteSurroundingText(before, after);
            changed();
            takeUnknown(more);
            return done;
        }

        @Override
        public boolean deleteSurroundingTextInCodePoints(int before, int after) {
            if (gone()) return false;
            int known = text.toString().codePointCount(0, text.length());
            if (before > known && getComposingSpanStart(text) < 0) return deleteSurroundingText(text.length() + before - known, 0);
            boolean done = super.deleteSurroundingTextInCodePoints(before, after);
            changed();
            return done;
        }

        @Override
        public boolean setSelection(int start, int end) {
            if (gone()) return false;
            changed();
            return true;
        }

        @Override
        public boolean performEditorAction(int action) {
            if (gone()) return false;
            super.finishComposingText();
            changed();
            heard(ENTER, session, told, 0, "");
            return true;
        }

        /** Keyboards send some of what they type as keys. Kept in order with the rest by not going through the window. */
        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            if (gone()) return false;
            boolean down = event.getAction() == KeyEvent.ACTION_DOWN;
            switch (event.getKeyCode()) {
                case KeyEvent.KEYCODE_DEL:
                    if (down) erase();
                    return true;
                case KeyEvent.KEYCODE_ENTER:
                case KeyEvent.KEYCODE_NUMPAD_ENTER:
                    return !down || performEditorAction(EditorInfo.IME_ACTION_UNSPECIFIED);
                case KeyEvent.KEYCODE_DPAD_LEFT:
                case KeyEvent.KEYCODE_DPAD_RIGHT:
                    // On a phone it is the cursor that is moved, not what has focus.
                    if (!isTv()) return true;
                    break;
                default:
                    int letter = event.getUnicodeChar();
                    if (letter > 0 && !Character.isISOControl(letter) && !event.isCtrlPressed()) {
                        return !down || commitText(new String(Character.toChars(letter)), 1);
                    }
            }
            return super.sendKeyEvent(event);
        }

        /** One letter as a person sees it, which may be several to the machine. */
        private void erase() {
            super.finishComposingText();
            changed();
            int end = text.length();
            if (end == 0) {
                takeUnknown(1);
                return;
            }
            BreakIterator letters = BreakIterator.getCharacterInstance();
            letters.setText(text.toString());
            text.delete(Math.max(letters.preceding(end), 0), end);
            changed();
        }
    }
}
