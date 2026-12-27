package io.github.bebhuvan.yawp.ui.components

import androidx.compose.runtime.Composable

/**
 * What the floating button reads on the screen and why, asked every time it is turned on. Google Play requires this
 * wording to be here, on its own, and agreed to (DECISIONS.md D88); until then the service looks at nothing.
 */
@Composable
fun FloatingMicConsent(onAgree: () -> Unit, onDecline: () -> Unit) {
    YawpConfirmDialog(
        title = "Let the floating button type for you?",
        body = "For this, yawp uses Android's AccessibilityService API. It is only for typing by voice.\n\n" +
            "What it reads: which app and text field you are in, whether a keyboard is showing, and the text already " +
            "in that field, so your words go in at the cursor. To find the field it may look through the page around " +
            "it.\n\n" +
            "What it does: shows a small button while you type, and puts what you say into the field. If it cannot, " +
            "it copies your words for you to paste. It does not work in password fields.\n\n" +
            "What it keeps: nothing it reads on your screen is saved or sent anywhere. What you say is kept in yawp's " +
            "history for as long as you chose in Settings. If you turned on Auto-clean, it goes to the AI provider " +
            "you chose, with the names you taught yawp. That is also so in private browsing, which the button cannot " +
            "recognise: use the yawp keyboard there.\n\n" +
            "After you agree, turn on \"yawp Floating Mic\" in Android's Accessibility settings. You can turn it off " +
            "at any time, there or in yawp's Settings.",
        confirmLabel = "Agree",
        dismissLabel = "No thanks",
        onConfirm = onAgree,
        onDismiss = onDecline,
    )
}
