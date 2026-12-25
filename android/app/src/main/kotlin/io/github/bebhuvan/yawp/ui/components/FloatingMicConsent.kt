package io.github.bebhuvan.yawp.ui.components

import androidx.compose.runtime.Composable

/**
 * What the floating button reads on the screen and why, asked every time it is turned on. Google Play requires this
 * wording to be here, on its own, and agreed to (DECISIONS.md D87); until then the service looks at nothing.
 */
@Composable
fun FloatingMicConsent(onAgree: () -> Unit, onDecline: () -> Unit) {
    YawpConfirmDialog(
        title = "Let the floating button type for you?",
        body = "For this, yawp uses Android's AccessibilityService API. It is only for typing by voice.\n\n" +
            "What it reads: which app and text field you are in, whether a keyboard is showing, and the text already " +
            "in that field, so your words go in at the cursor. To find the field it may look through the page around " +
            "it.\n\n" +
            "What it does: shows a small button while you type, and puts what you say into the field. It never works " +
            "in password fields.\n\n" +
            "What it keeps: nothing it reads on your screen is saved or sent anywhere. Your dictations are kept in " +
            "yawp's history on this phone. If you turn on Auto-clean, the words you dictate go to the AI provider " +
            "you chose.\n\n" +
            "You can turn this off at any time, in yawp's Settings or in Android's Accessibility settings.",
        confirmLabel = "Agree",
        dismissLabel = "No thanks",
        scrolls = true,
        onConfirm = onAgree,
        onDismiss = onDecline,
    )
}
