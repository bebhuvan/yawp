package io.github.bebhuvan.yawp.ime

import android.text.InputType
import android.view.inputmethod.EditorInfo

/** Whether a field with this [inputType] hides what is typed into it. */
internal fun isPasswordInputType(inputType: Int): Boolean {
    val variation = inputType and InputType.TYPE_MASK_VARIATION
    return when (inputType and InputType.TYPE_MASK_CLASS) {
        InputType.TYPE_CLASS_TEXT ->
            variation == InputType.TYPE_TEXT_VARIATION_PASSWORD ||
                variation == InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD ||
                variation == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD

        InputType.TYPE_CLASS_NUMBER -> variation == InputType.TYPE_NUMBER_VARIATION_PASSWORD
        else -> false
    }
}

/**
 * Whether what is said into a field must be typed there and kept nowhere: a password, or a field
 * whose app asks keyboards not to learn from it, as private browsing does.
 */
internal fun isPrivateField(inputType: Int, imeOptions: Int): Boolean =
    isPasswordInputType(inputType) || imeOptions and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING != 0

/**
 * Undo deletes by length, so it is only safe while the text yawp typed is still what stands
 * before the cursor; after typing, sending or moving the cursor it would eat other words.
 */
internal fun canUndoCommit(committed: String, beforeCursor: CharSequence?): Boolean =
    committed.isNotEmpty() && beforeCursor?.toString() == committed

/**
 * Maximum composing preview length pushed into a target app's InputConnection. Longer dictations
 * keep streaming in yawp's own preview strip and commit whole on stop, preventing WebViews and
 * rich-text editors from flickering or dropping multi-thousand-character composing spans.
 */
internal const val MAX_COMPOSING_PREVIEW_CHARS = 400

internal fun shouldUpdateComposingPreview(previewText: String): Boolean =
    previewText.length <= MAX_COMPOSING_PREVIEW_CHARS
