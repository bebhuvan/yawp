package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.data.PageName
import io.github.bebhuvan.yawp.ui.components.YawpHairline
import io.github.bebhuvan.yawp.ui.components.YawpInkButton
import io.github.bebhuvan.yawp.ui.theme.AlbertSans
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors

/**
 * The folders something can be moved to, a new one among them. [current] is left out, and "No
 * folder" offered when there is one (DECISIONS.md D63).
 */
@Composable
fun FolderMenu(
    expanded: Boolean,
    pages: PagesState,
    current: String?,
    onDismiss: () -> Unit,
    onChoose: (String?) -> Unit,
) {
    val colors = LocalYawpColors.current
    var naming by remember { mutableStateOf(false) }

    @Composable
    fun item(label: String, dim: Boolean = false, onClick: () -> Unit) = DropdownMenuItem(
        text = {
            Text(
                label,
                color = if (dim) colors.dim else colors.ink,
                fontSize = 14.5.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        },
        onClick = {
            onDismiss()
            onClick()
        },
    )

    DropdownMenu(
        expanded = expanded,
        onDismissRequest = onDismiss,
        modifier = Modifier
            .background(colors.dialog)
            .border(1.dp, colors.line, RoundedCornerShape(8.dp)),
    ) {
        if (current != null) item("No folder") { onChoose(null) }
        for (folder in pages.folders) {
            if (folder != current) item(folder) { onChoose(folder) }
        }
        item("New folder…", dim = true) { naming = true }
    }
    if (naming) {
        FolderNameDialog(
            heading = "New folder",
            name = "",
            action = "Create",
            onDone = { name ->
                naming = false
                pages.createFolder(name) { onChoose(it) }
            },
            onDismiss = { naming = false },
        )
    }
}

@Composable
fun FolderNameDialog(
    heading: String,
    name: String,
    action: String,
    onDone: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalYawpColors.current
    var typed by remember { mutableStateOf(TextFieldValue(name, TextRange(0, name.length))) }
    val focus = remember { FocusRequester() }
    val ready = PageName.fromTyped(typed.text).let { it != null && it != name }
    LaunchedEffect(Unit) { focus.requestFocus() }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.dialog,
        title = { Text(heading, fontSize = 22.sp, fontWeight = FontWeight.Medium, color = colors.ink) },
        text = {
            Column {
                BasicTextField(
                    value = typed,
                    onValueChange = { typed = it },
                    singleLine = true,
                    cursorBrush = SolidColor(colors.ink),
                    textStyle = TextStyle(fontFamily = AlbertSans, fontSize = 17.sp, color = colors.ink),
                    keyboardOptions = KeyboardOptions(
                        capitalization = KeyboardCapitalization.Sentences,
                        imeAction = ImeAction.Done,
                    ),
                    keyboardActions = KeyboardActions(onDone = { if (ready) onDone(typed.text) }),
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(vertical = 8.dp)
                        .focusRequester(focus)
                        .semantics { contentDescription = "Folder name" },
                )
                YawpHairline()
            }
        },
        confirmButton = { YawpInkButton(text = action, enabled = ready, onClick = { onDone(typed.text) }) },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Cancel", color = colors.dim, fontWeight = FontWeight.SemiBold)
            }
        },
    )
}
