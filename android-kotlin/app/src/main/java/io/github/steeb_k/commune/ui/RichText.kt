package io.github.steeb_k.commune.ui

import androidx.compose.foundation.clickable
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.core.FfiRichBlock
import io.github.steeb_k.commune.core.FfiRichBlockKind
import io.github.steeb_k.commune.core.FfiRichInline
import io.github.steeb_k.commune.core.FfiRichMention

/// The document of a text message: the blocks the core built from its
/// formatted body — or its plain body — drawn the way the GTK history
/// draws them. Quotes get a bar down their left, list items their marker,
/// code its monospace box; mentions are pills and links open.
@Composable
fun RichBody(
    state: CommuneState,
    blocks: List<FfiRichBlock>,
    style: TextStyle,
    color: Color,
    modifier: Modifier = Modifier,
    onLongPress: (() -> Unit)? = null,
) {
    androidx.compose.runtime.CompositionLocalProvider(LocalBodyLongPress provides onLongPress) {
        Column(modifier = modifier) {
            blocks.forEachIndexed { index, block ->
                if (index > 0) Spacer(Modifier.height(4.dp))
                RichBlock(state, block, style, color)
            }
        }
    }
}

@Composable
private fun RichBlock(state: CommuneState, block: FfiRichBlock, style: TextStyle, color: Color) {
    // The row takes the height of its text, so the quote bars can fill it.
    Row(modifier = Modifier.height(IntrinsicSize.Min)) {
        // One bar per quote the block sits in, the GTK `quote` border.
        repeat(block.quoteDepth.toInt()) {
            Box(
                modifier = Modifier
                    .padding(end = 8.dp)
                    .width(3.dp)
                    .fillMaxHeight()
                    .clip(RoundedCornerShape(2.dp))
                    .background(MaterialTheme.colorScheme.outlineVariant),
            )
        }
        // The marker column sits inside the indentation of its list.
        val indent = block.indent.toInt()
        if (indent > 0) {
            Spacer(Modifier.width((12 * (indent - 1)).dp))
            Box(modifier = Modifier.width(22.dp)) {
                block.marker?.let { marker ->
                    Text(marker, style = style, color = color)
                }
            }
        }

        Box(modifier = Modifier.weight(1f, fill = false)) {
            when (val kind = block.kind) {
                is FfiRichBlockKind.Paragraph ->
                    RichLine(state, block.inlines, block.isEmoticonsOnly, style, color)
                is FfiRichBlockKind.Heading -> RichLine(
                    state,
                    block.inlines,
                    block.isEmoticonsOnly,
                    headingStyle(kind.level.toInt(), style),
                    color,
                )
                is FfiRichBlockKind.Summary -> RichLine(
                    state,
                    block.inlines,
                    block.isEmoticonsOnly,
                    style.copy(fontWeight = FontWeight.Bold),
                    color,
                )
                is FfiRichBlockKind.Table -> TableBlock(state, kind, style, color)
                is FfiRichBlockKind.Code -> CodeBlock(kind.text, style)
                is FfiRichBlockKind.Rule -> HorizontalDivider(
                    modifier = Modifier.padding(vertical = 4.dp),
                )
            }
        }
    }
}

/// The type of a heading: the GTK `h1`–`h6` scale, over the body size.
@Composable
private fun headingStyle(level: Int, base: TextStyle): TextStyle {
    val typography = MaterialTheme.typography
    val sized = when (level) {
        1 -> typography.headlineSmall
        2 -> typography.titleLarge
        3 -> typography.titleMedium
        else -> typography.titleSmall
    }
    return base.copy(
        fontSize = sized.fontSize,
        lineHeight = sized.lineHeight,
        fontWeight = FontWeight.Bold,
    )
}

/// A code block: the code in a box that scrolls sideways, and a button in
/// its corner that copies the whole of it — selecting text inside a
/// message is not something a long press does here, so without the button
/// the only way to the code was to copy the entire message.
@Composable
private fun CodeBlock(text: String, style: TextStyle) {
    val clipboard = androidx.compose.ui.platform.LocalClipboardManager.current
    val context = androidx.compose.ui.platform.LocalContext.current
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(6.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant),
    ) {
        Box(
            modifier = Modifier
                .horizontalScroll(rememberScrollState())
                // Room for the button, so the first line is not under it.
                .padding(start = 8.dp, end = 36.dp, top = 6.dp, bottom = 6.dp),
        ) {
            Text(
                text,
                style = style.copy(fontFamily = FontFamily.Monospace),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                softWrap = false,
            )
        }
        androidx.compose.material3.Icon(
            androidx.compose.material.icons.Icons.Outlined.ContentCopy,
            contentDescription = "Copy code",
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier
                .align(Alignment.TopEnd)
                .padding(2.dp)
                .clip(RoundedCornerShape(6.dp))
                .background(MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.9f))
                .clickable {
                    clipboard.setText(androidx.compose.ui.text.AnnotatedString(text.trimEnd('\n')))
                    // Android 13 and later show their own confirmation.
                    if (android.os.Build.VERSION.SDK_INT < 33) {
                        android.widget.Toast
                            .makeText(context, "Code copied", android.widget.Toast.LENGTH_SHORT)
                            .show()
                    }
                }
                .padding(6.dp)
                .size(16.dp),
        )
    }
}

/// Where the lines of a table fall, once it is measured: the left edge of
/// each column and the top edge of each row, and after the last of each the
/// edge that closes the table.
private data class TableGrid(val columnEdges: List<Int>, val rowEdges: List<Int>)

/// A table: a grid whose columns are as wide as their widest cell, each
/// cell a line of runs with its formatting, links and pills. A cell wraps
/// past a fixed width, and a table wider than the message scrolls sideways
/// inside it, the way a code block does, so the bubble never grows past
/// the screen.
///
/// The rows may be of different lengths — `colspan` and `rowspan` do not
/// reach the app — and a short row is filled up with empty cells.
@Composable
private fun TableBlock(
    state: CommuneState,
    table: FfiRichBlockKind.Table,
    style: TextStyle,
    color: Color,
) {
    val columns = table.rows.maxOfOrNull { it.cells.size } ?: 0
    // The lines and the header tint come from the text color, so they read
    // in either bubble and in both themes.
    val base = if (color == Color.Unspecified) MaterialTheme.colorScheme.onSurface else color
    val lineColor = base.copy(alpha = 0.25f)
    val headerColor = base.copy(alpha = 0.08f)
    val headerRows = table.rows.map { row ->
        List(columns) { column -> row.cells.getOrNull(column)?.isHeader ?: row.isHeader }
    }
    val density = androidx.compose.ui.platform.LocalDensity.current
    val maxCellWidth = with(density) { 220.dp.roundToPx() }
    val line = with(density) { 1.dp.roundToPx().coerceAtLeast(1) }
    var grid by remember { mutableStateOf(TableGrid(emptyList(), emptyList())) }

    Column {
        if (table.caption.isNotEmpty()) {
            RichLine(state, table.caption, false, style.copy(fontStyle = FontStyle.Italic), color)
            Spacer(Modifier.height(4.dp))
        }
        if (columns == 0) return@Column

        Layout(
            content = {
                table.rows.forEachIndexed { rowIndex, row ->
                    repeat(columns) { column ->
                        val cell = row.cells.getOrNull(column)
                        Box(modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp)) {
                            if (cell != null && cell.inlines.isNotEmpty()) {
                                RichLine(
                                    state,
                                    cell.inlines,
                                    false,
                                    if (headerRows[rowIndex][column]) {
                                        style.copy(fontWeight = FontWeight.Bold)
                                    } else {
                                        style
                                    },
                                    color,
                                )
                            }
                        }
                    }
                }
            },
            modifier = Modifier
                .horizontalScroll(rememberScrollState())
                .drawBehind {
                    val columnEdges = grid.columnEdges
                    val rowEdges = grid.rowEdges
                    if (columnEdges.size != columns + 1 || rowEdges.size != table.rows.size + 1) {
                        return@drawBehind
                    }
                    val thickness = line.toFloat()
                    headerRows.forEachIndexed { rowIndex, headers ->
                        headers.forEachIndexed { column, isHeader ->
                            if (isHeader) {
                                drawRect(
                                    headerColor,
                                    topLeft = Offset(
                                        columnEdges[column].toFloat(),
                                        rowEdges[rowIndex].toFloat(),
                                    ),
                                    size = Size(
                                        (columnEdges[column + 1] - columnEdges[column]).toFloat(),
                                        (rowEdges[rowIndex + 1] - rowEdges[rowIndex]).toFloat(),
                                    ),
                                )
                            }
                        }
                    }
                    columnEdges.forEach { x ->
                        drawRect(lineColor, Offset(x.toFloat(), 0f), Size(thickness, size.height))
                    }
                    rowEdges.forEach { y ->
                        drawRect(lineColor, Offset(0f, y.toFloat()), Size(size.width, thickness))
                    }
                },
        ) { measurables, _ ->
            val cellConstraints = Constraints(maxWidth = maxCellWidth)
            val placeables = measurables.map { it.measure(cellConstraints) }
            val rowCount = placeables.size / columns
            val columnWidths = IntArray(columns)
            val rowHeights = IntArray(rowCount)
            placeables.forEachIndexed { index, placeable ->
                val row = index / columns
                val column = index % columns
                columnWidths[column] = maxOf(columnWidths[column], placeable.width)
                rowHeights[row] = maxOf(rowHeights[row], placeable.height)
            }

            // Each edge is where a line is drawn; the cell starts after it.
            val columnEdges = columnWidths.runningFold(0) { edge, width -> edge + line + width }
            val rowEdges = rowHeights.runningFold(0) { edge, height -> edge + line + height }
            grid = TableGrid(columnEdges, rowEdges)

            layout(columnEdges.last() + line, rowEdges.last() + line) {
                placeables.forEachIndexed { index, placeable ->
                    placeable.place(
                        columnEdges[index % columns] + line,
                        rowEdges[index / columns] + line,
                    )
                }
            }
        }
    }
}

/// What a long press on the message this text belongs to does. A link or
/// a mention pill takes the press for itself and calls it a tap when the
/// finger lifts, however long it was down — so a long press that happened
/// to start on a pill opened the Direct Chat dialog where the message's
/// menu was wanted. A press held as long as the platform's long press is
/// handed to this instead.
private val LocalBodyLongPress =
    androidx.compose.runtime.compositionLocalOf<(() -> Unit)?> { null }

/// A line of runs, as one annotated string with the emoticons placed
/// among the words.
@Composable
private fun RichLine(
    state: CommuneState,
    inlines: List<FfiRichInline>,
    isEmoticonsOnly: Boolean,
    style: TextStyle,
    color: Color,
) {
    // A message that is nothing but custom emoticons is presented like a
    // sticker: the emoticons large, as pictures of their own.
    if (isEmoticonsOnly) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            inlines.filterIsInstance<FfiRichInline.Emoticon>().forEach { emoticon ->
                EmoticonImage(state, emoticon.uri, emoticon.body, 64.dp)
                Spacer(Modifier.width(6.dp))
            }
        }
        return
    }

    val context = LocalContext.current
    val primary = MaterialTheme.colorScheme.primary
    val codeBackground = MaterialTheme.colorScheme.surfaceVariant
    val linkStyles = TextLinkStyles(
        style = SpanStyle(color = primary, textDecoration = TextDecoration.Underline),
    )
    val pillStyle = SpanStyle(
        color = primary,
        fontWeight = FontWeight.Bold,
        background = primary.copy(alpha = 0.12f),
    )

    val onLongPress = LocalBodyLongPress.current
    val longPressMs = androidx.compose.ui.platform.LocalViewConfiguration.current.longPressTimeoutMillis
    // When the finger that is on the text went down, by the clock the
    // pointer events are stamped with.
    val pressedAt = androidx.compose.runtime.remember { longArrayOf(0L, 0L) }
    val open: (String) -> Unit = { uri ->
        if (onLongPress != null && pressedAt[1] - pressedAt[0] >= longPressMs) {
            onLongPress()
        } else {
            openLink(state, context, uri)
        }
    }

    val inlineContent = mutableMapOf<String, InlineTextContent>()
    val annotated = buildAnnotatedString {
        inlines.forEachIndexed { index, inline ->
            when (inline) {
                is FfiRichInline.Text -> {
                    val span = spanStyle(inline, codeBackground)
                    val link = inline.link
                    if (link != null) {
                        withLink(
                            LinkAnnotation.Clickable(
                                tag = link,
                                styles = linkStyles,
                                linkInteractionListener = { open(link) },
                            ),
                        ) {
                            withStyle(span) { append(inline.text) }
                        }
                    } else {
                        withStyle(span) { append(inline.text) }
                    }
                }
                is FfiRichInline.Mention -> {
                    val target = mentionTarget(inline.kind)
                    if (target != null) {
                        withLink(
                            LinkAnnotation.Clickable(
                                tag = target,
                                linkInteractionListener = { open(target) },
                            ),
                        ) {
                            withStyle(pillStyle) { append(" ${inline.name} ") }
                        }
                    } else {
                        withStyle(pillStyle) { append(" ${inline.name} ") }
                    }
                }
                is FfiRichInline.Emoticon -> {
                    val id = "emoticon-$index"
                    inlineContent[id] = InlineTextContent(
                        Placeholder(
                            width = 1.4.em,
                            height = 1.4.em,
                            placeholderVerticalAlign = PlaceholderVerticalAlign.TextCenter,
                        ),
                    ) {
                        EmoticonImage(state, inline.uri, inline.body, 24.dp)
                    }
                    appendInlineContent(id, inline.body.ifEmpty { "�" })
                }
            }
        }
    }

    Text(
        annotated,
        style = style,
        color = color,
        inlineContent = inlineContent,
        // Only watched, on the way down to the links: nothing is consumed.
        modifier = Modifier.pointerInput(Unit) {
            awaitPointerEventScope {
                while (true) {
                    val event = awaitPointerEvent(androidx.compose.ui.input.pointer.PointerEventPass.Initial)
                    val change = event.changes.firstOrNull() ?: continue
                    when (event.type) {
                        androidx.compose.ui.input.pointer.PointerEventType.Press -> {
                            pressedAt[0] = change.uptimeMillis
                            pressedAt[1] = change.uptimeMillis
                        }
                        androidx.compose.ui.input.pointer.PointerEventType.Release ->
                            pressedAt[1] = change.uptimeMillis
                        else -> {}
                    }
                }
            }
        },
    )
}

/// The appearance of a run.
private fun spanStyle(inline: FfiRichInline.Text, codeBackground: Color): SpanStyle {
    val decorations = buildList {
        if (inline.underline) add(TextDecoration.Underline)
        if (inline.strikethrough) add(TextDecoration.LineThrough)
    }
    val shift = when {
        inline.superscript -> BaselineShift.Superscript
        inline.subscript -> BaselineShift.Subscript
        else -> null
    }
    return SpanStyle(
        fontWeight = if (inline.bold) FontWeight.Bold else null,
        fontStyle = if (inline.italic) FontStyle.Italic else null,
        textDecoration = if (decorations.isEmpty()) null else TextDecoration.combine(decorations),
        fontFamily = if (inline.code) FontFamily.Monospace else null,
        background = inline.bgColor?.let(::cssColor) ?: if (inline.code) codeBackground else Color.Unspecified,
        color = inline.color?.let(::cssColor) ?: Color.Unspecified,
        baselineShift = shift,
        fontSize = if (shift != null) 11.sp else androidx.compose.ui.unit.TextUnit.Unspecified,
    )
}

/// A CSS color as the message wrote it — `#rrggbb` or a name — or nothing
/// if it is not one.
private fun cssColor(value: String): Color? = try {
    Color(android.graphics.Color.parseColor(value.trim()))
} catch (_: IllegalArgumentException) {
    null
}

/// The link a mention pill opens: a matrix.to permalink, which the core
/// parses back into what it points at.
private fun mentionTarget(kind: FfiRichMention): String? = when (kind) {
    is FfiRichMention.User -> "https://matrix.to/#/${android.net.Uri.encode(kind.userId)}"
    is FfiRichMention.Room -> {
        val via = kind.via.joinToString("&") { "via=${android.net.Uri.encode(it)}" }
        val query = if (via.isEmpty()) "" else "?$via"
        "https://matrix.to/#/${android.net.Uri.encode(kind.roomIdOrAlias)}$query"
    }
    is FfiRichMention.AtRoom -> null
}

/// Open a link from a message: a Matrix link opens in the app, the way the
/// GTK app routes one — the room, or a dialog for what it points at —
/// and anything else goes to whatever application claims it.
private fun openLink(state: CommuneState, context: android.content.Context, uri: String) {
    if (state.openMatrixLink(uri)) return

    try {
        context.startActivity(
            android.content.Intent(
                android.content.Intent.ACTION_VIEW,
                android.net.Uri.parse(uri),
            ),
        )
    } catch (_: Exception) {
        // Nothing claims the scheme; the text still reads.
    }
}

/// A custom emoticon, fetched from the homeserver like any pack image.
@Composable
private fun EmoticonImage(
    state: CommuneState,
    mxcUri: String,
    body: String,
    size: androidx.compose.ui.unit.Dp,
) {
    var path by remember(mxcUri) { mutableStateOf<String?>(null) }
    LaunchedEffect(mxcUri) { path = state.fetchMxcPath(mxcUri) }

    val current = path
    if (current == null) {
        Box(modifier = Modifier.size(size))
    } else {
        MediaImage(
            current,
            contentDescription = body,
            modifier = Modifier.size(size),
            targetSizePx = 192,
        )
    }
}
