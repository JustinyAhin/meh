package tools.meh.phone

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.*
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import org.json.JSONObject

private object Edge {
    val icon = 7.dp
    val indent = 20.dp
    val arrow = 14.dp
    val aroundArrow = 28.dp
    val face = 18.dp
    val iconAlone = icon + (face - Size.iconAlone) / 2
    val words = 33.dp
    val besideIconAlone = words - iconAlone - Size.iconAlone
}

@Composable
fun Sidebar(gateway: Gateway, acts: Acts, trail: Trail, hide: (() -> Unit)? = null) {
    val look = LocalLook.current
    val focus = LocalFocusManager.current
    val device = if (LocalConfiguration.current.smallestScreenWidthDp >= 600) "tablet" else "phone"
    var looking by remember { mutableStateOf(gateway.shot == "jump") }
    var showsReachability by remember { mutableStateOf(gateway.shot == "reachability") }
    var query by remember { mutableStateOf(if (looking) gateway.typed.orEmpty() else "") }
    val typed = query.trim()
    val groups = gateway.found?.takeIf { it.str("typed") == typed }?.rows("groups").orEmpty()
    fun stop() {
        focus.clearFocus()
        looking = false
        query = ""
    }
    fun go(place: Place) {
        stop()
        gateway.ask("chose", "thread" to (place as? Place.Thread)?.id)
        trail.go(place)
    }
    fun found(row: JSONObject) {
        val place = row.obj("place") ?: return
        if (place.has("project") && !place.has("page")) {
            gateway.lastProject = place.str("project")
            gateway.ask("compose", "project" to place.str("project"))
        }
        Place.found(place)?.let(::go)
    }
    LaunchedEffect(typed, gateway.standing) {
        if (typed.isBlank()) gateway.found = null
        else {
            delay(120)
            gateway.ask("jump", "typed" to typed)
        }
    }
    var selection by remember { mutableStateOf<Set<String>?>(null) }
    val selected = selection
    if (selected != null) {
        ChatPicker(gateway, selected) { selection = it }
        return
    }
    BackHandler(looking) { stop() }
    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().height(Size.bar.grown).padding(start = if (looking) 0.dp else Edge.icon),
            verticalAlignment = Alignment.CenterVertically
        ) {
            if (looking) {
                val requester = remember { FocusRequester() }
                val still = LocalStill.current
                LaunchedEffect(Unit) { if (!still) requester.requestFocus() }
                Row(
                    Modifier.height(Size.row).background(if (look.isDark) look.raise else look.ink, RoundedCornerShape(Rounded.card))
                        .padding(start = Edge.iconAlone),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Edge.besideIconAlone)
                ) {
                    Icon("search", Size.iconAlone)
                    BasicTextField(
                        query, { query = it }, Modifier.weight(1f).focusRequester(requester)
                            .semantics { contentDescription = "Jump to anything" },
                        singleLine = true, textStyle = Type.threadTitle.copy(color = look.text),
                        cursorBrush = SolidColor(look.text),
                        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Go),
                        keyboardActions = KeyboardActions(onGo = { groups.firstOrNull()?.rows("found")?.firstOrNull()?.let(::found) })
                    ) { field ->
                        if (query.isEmpty()) Text("Jump to anything", color = look.quiet, style = Type.threadTitle)
                        field()
                    }
                    IconButton("x", "Stop looking", action = ::stop)
                }
            } else {
                Icon("meh-face", Edge.face, look.text)
                Spacer(Modifier.width(Edge.words - Edge.icon - Edge.face))
                Text("meh", Modifier.weight(1f).semantics { heading() }, color = look.text, style = Type.name)
                Row(Modifier.offset(x = 7.dp)) {
                    IconButton("search", "Jump to anything") { looking = true }
                    if (hide != null) IconButton("panel-left", "Hide the sidebar", action = hide)
                }
            }
        }
        if (typed.isEmpty()) {
            SidebarAction("plus", "New thread", trail.place == Place.New) { go(Place.New) }
        }
        val sections = if (typed.isEmpty()) gateway.state.rows("sections") else groups
        val projects = if (looking) emptyList() else sections.filter { it.bool("draggable") }
        val ids = projects.map { it.str("project") }
        fun move(source: Int, target: Int) {
            gateway.ask("move_project", "source" to ids[source], "target" to ids[target], "after" to (source < target))
        }
        val indices = ids.withIndex().associate { it.value to it.index }
        SidebarList(Modifier.fillMaxWidth().weight(1f), projects, ids, ::move) {
            for (section in sections) {
                val pins = section.str("group") == "pinned"
                val index = if (section.bool("draggable")) indices[section.str("project")] ?: -1 else -1
                item(key = if (index < 0) null else ids[index]) {
                    if (pins) Spacer(Modifier.height(Size.abovePins))
                    else SectionHeading(section, index, ids.size, ::move) {
                        gateway.ask(
                            "fold_project", "project" to section.str("project"),
                            "chats" to !section.bool("draggable"), "folded" to !section.bool("folded")
                        )
                    }
                }
                if (typed.isEmpty()) {
                    items(section.rows("rows"), key = { section.str("id") + it.str("thread") }) { row ->
                        val place = Place.Thread(row.str("thread"))
                        ThreadRow(
                            gateway, acts, row, pins, trail.place == place, { selection = setOf(row.str("thread")) }
                        ) { go(place) }
                    }
                } else {
                    items(section.rows("found")) { row -> Result(row) { found(row) } }
                }
            }
            if (sections.isEmpty()) item {
                val line = when {
                    typed.isNotEmpty() -> "No matches."
                    gateway.state.bool("synced") -> "No threads yet."
                    gateway.standing == "connecting" -> "Loading threads…"
                    gateway.standing == "suspended" -> "Threads will show up once this $device is resumed."
                    else -> "Threads will show up once ${gateway.name.ifEmpty { "your gateway" }} is back."
                }
                Text(line, Modifier.padding(Edge.icon), style = Type.threadTitle, color = look.quiet)
            }
        }
        if (!looking) {
            Row(
                Modifier.fillMaxWidth().padding(top = 4.dp).height(TalkSize.besideOthers.height),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(2.dp)
            ) {
                Box(Modifier.weight(1f)) {
                    SidebarAction("settings", "Settings", trail.place is Place.Settings) { go(Place.Settings()) }
                }
                gateway.cutOff(device)?.let { cutOff ->
                    ReachabilityButton(cutOff, gateway.outboxWaiting, showsReachability) { showsReachability = true }
                }
                Box(Modifier.offset(x = 7.dp), contentAlignment = Alignment.Center) {
                    val active = trail.place == Place.Notifications
                    val news = gateway.state.str("news")
                    val updating = gateway.state.str("updating")
                    val label = when (news) {
                        "" -> if (updating.isEmpty()) "Inbox" else "Inbox, updating"
                        "needs_you" -> "Inbox, needs you"
                        else -> "Inbox, new"
                    }
                    IconButton("bell", label, active) { go(Place.Notifications) }
                    if (news.isNotEmpty()) SidebarMark(active) { StateMark(news) }
                    else if (updating.isNotEmpty()) SidebarMark(active) { BellUpdate(updating) }
                }
            }
            if (showsReachability) ReachabilitySheet(gateway) { showsReachability = false }
        }
    }
}

private class ProjectDrag(val source: Int, val start: Offset, val top: Int, val height: Int, val viewport: Int) {
    private val scroll = (source * height - top).coerceAtLeast(0)
    val list = LazyListState(scroll / height, scroll % height)
    var position by mutableStateOf(start)
    var moved by mutableStateOf(false)

    private fun inside() = moved && position.x in 0f..list.layoutInfo.viewportSize.width.toFloat() &&
        position.y in 0f..viewport.toFloat()

    fun scrollSpeed(): Float {
        if (!inside()) return 0f
        val edge = minOf(height.toFloat(), viewport / 3f)
        return when {
            position.y < edge -> -edge * 8
            position.y > viewport - edge -> edge * 8
            else -> 0f
        }
    }

    fun target(): Int? {
        val layout = list.layoutInfo
        if (!inside()) return null
        val y = position.y - layout.beforeContentPadding
        return layout.visibleItemsInfo.firstOrNull { y >= it.offset && y < it.offset + it.size }?.index?.takeUnless { it == source }
    }
}

@Composable
private fun SidebarList(
    modifier: Modifier, projects: List<JSONObject>, ids: List<String>, move: (Int, Int) -> Unit, content: LazyListScope.() -> Unit
) {
    val list = rememberLazyListState()
    var drag by remember(ids) { mutableStateOf<ProjectDrag?>(null) }
    val currentMove by rememberUpdatedState(move)
    BackHandler(drag != null) { drag = null }
    val gestures = if (ids.size < 2) Modifier else Modifier.pointerInput(ids) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            fun headerAt(y: Float) = list.layoutInfo.visibleItemsInfo.firstOrNull {
                y >= it.offset && y < it.offset + it.size
            }
            val key = headerAt(down.position.y)?.key as? String ?: return@awaitEachGesture
            val source = ids.indexOf(key)
            if (source < 0 || list.isScrollInProgress || currentEvent.changes.size != 1) return@awaitEachGesture
            var held = down.position
            val interrupted = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                while (true) {
                    val change = awaitPointerEvent().changes.singleOrNull() ?: break
                    if (change.id != down.id || !change.pressed || change.isConsumed) break
                    if ((change.position - down.position).getDistance() > viewConfiguration.touchSlop) break
                    if (awaitPointerEvent(PointerEventPass.Final).changes.any { it.isConsumed }) break
                    held = change.position
                }
                true
            }
            if (interrupted == true || list.isScrollInProgress) return@awaitEachGesture
            val header = headerAt(held.y) ?: return@awaitEachGesture
            if (header.key != key) return@awaitEachGesture
            val active = ProjectDrag(source, held, header.offset, header.size, size.height)
            drag = active
            try {
                while (true) {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                    val change = event.changes.singleOrNull() ?: break
                    if (drag !== active || change.id != down.id || change.isConsumed) break
                    change.consume()
                    active.position = change.position
                    if ((change.position - active.start).getDistance() > viewConfiguration.touchSlop) active.moved = true
                    if (!change.pressed) {
                        active.target()?.let { currentMove(source, it) }
                        break
                    }
                }
            } finally {
                drag = null
            }
        }
    }
    Box(modifier.then(gestures)) {
        val active = drag
        if (active == null) {
            LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = PaddingValues(bottom = Edge.icon), content = content)
        } else {
            CompactProjects(projects, active)
        }
    }
}

@Composable
private fun CompactProjects(projects: List<JSONObject>, drag: ProjectDrag) {
    val look = LocalLook.current
    val density = LocalDensity.current
    val height = with(density) { drag.height.toDp() }
    val padding = with(density) {
        PaddingValues(
            top = (drag.top - drag.source * drag.height).coerceAtLeast(0).toDp(),
            bottom = (drag.viewport - drag.top - (projects.size - drag.source) * drag.height).coerceAtLeast(0).toDp()
        )
    }
    val target by remember(drag) { derivedStateOf { drag.target() } }
    LaunchedEffect(drag) {
        snapshotFlow { drag.scrollSpeed() }.collectLatest { speed ->
            if (speed == 0f) return@collectLatest
            var previous = withFrameNanos { it }
            while (true) {
                val now = withFrameNanos { it }
                if (drag.list.scrollBy(speed * ((now - previous) / 1_000_000_000f)) == 0f) break
                previous = now
            }
        }
    }
    LazyColumn(Modifier.fillMaxSize(), state = drag.list, contentPadding = padding, userScrollEnabled = false) {
        items(projects.size, key = { projects[it].str("project") }) { index ->
            val held = index == drag.source
            Box(Modifier.fillMaxWidth().height(height).pick(held, look, Rounded.control)) {
                Row(
                    Modifier.fillMaxSize().padding(horizontal = Edge.icon),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    if (held) Canvas(Modifier.size(Edge.arrow)) {
                        for (x in listOf(5, 9)) for (y in listOf(3, 7, 11)) {
                            drawCircle(look.quiet, 1.dp.toPx(), Offset(x.dp.toPx(), y.dp.toPx()))
                        }
                    } else Spacer(Modifier.width(Edge.arrow))
                    SectionName(projects[index], if (held) look.text else look.quiet)
                }
                if (index == target) {
                    val edge = if (index > drag.source) Alignment.BottomCenter else Alignment.TopCenter
                    Spacer(Modifier.align(edge).fillMaxWidth().height(2.dp).background(look.news))
                }
            }
        }
    }
}

@Composable
private fun SectionHeading(section: JSONObject, index: Int, count: Int, move: (Int, Int) -> Unit, toggle: () -> Unit) {
    val folded = if (section.isNull("folded")) null else section.bool("folded")
    val hidden = section.obj("hides")
    val action = if (folded == null) Modifier else Modifier.press(action = toggle).semantics {
        if (index >= 0) customActions = buildList {
            if (index > 0) add(CustomAccessibilityAction("Move up") { move(index, index - 1); true })
            if (index + 1 < count) add(CustomAccessibilityAction("Move down") { move(index, index + 1); true })
        }
        stateDescription = if (folded) "Folded" + (hidden?.let { ", " + it.str("says") } ?: "") else "Unfolded"
    }
    Row(
        action.fillMaxWidth().semantics(mergeDescendants = true) { heading() }
            .padding(top = Size.aboveProject, start = Edge.icon, end = Edge.icon).heightIn(min = Size.project),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        if (folded != null) Icon(if (folded) "chevron-right" else "chevron-down", Edge.arrow)
        SectionName(section, LocalLook.current.quiet)
        if (hidden != null) StateMark(hidden.str("state"), hidden.bool("working"))
    }
}

@Composable
private fun RowScope.SectionName(section: JSONObject, color: Color) {
    Text(section.str("name"), Modifier.weight(1f), color = color,
        style = Type.sans(Size.besideTitle, FontWeight.SemiBold), maxLines = 1, overflow = TextOverflow.Ellipsis)
}

@Composable
private fun SidebarAction(icon: String, label: String, active: Boolean, needs: Boolean = false, action: () -> Unit) {
    val look = LocalLook.current
    Row(
        Modifier.fillMaxWidth().height(Size.thread).pick(active, look).press(action = action).padding(start = Edge.iconAlone, end = 7.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Edge.besideIconAlone)
    ) {
        Icon(icon, Size.iconAlone)
        Text(label, Modifier.weight(1f), style = Type.threadTitle, color = if (active) look.text else look.quiet)
        if (needs) StateMark("needs_you")
    }
}

private fun Modifier.pick(active: Boolean, look: Look, corner: Dp = Rounded.card) = if (active) {
    background(look.pick, RoundedCornerShape(corner)).semantics { selected = true }
} else this

@Composable
private fun ChatPicker(gateway: Gateway, selected: Set<String>, change: (Set<String>?) -> Unit) {
    DisposableEffect(gateway) {
        gateway.ask("selecting_chats", "on" to true)
        onDispose { gateway.ask("selecting_chats", "on" to false) }
    }
    val look = LocalLook.current
    val chats = gateway.state.rows("sections").flatMap { it.rows("rows") }.filter { !it.isNull("chat_role") }
    val picked = chats.filter { it.str("thread") in selected }
    val main = picked.firstOrNull { it.str("chat_role") == "main" }
    val choices = picked.filter { it.str("chat_role") != "member" && (main == null || it == main) }
    var choosingMain by remember { mutableStateOf(false) }
    fun back() {
        if (choosingMain) choosingMain = false else change(null)
    }
    BackHandler { back() }
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            PlainButton(if (choosingMain) "Back" else "Cancel") { back() }
            if (!choosingMain) PlainButton("Next (${picked.size})", isOn = picked.size >= 2 && choices.isNotEmpty()) {
                choosingMain = true
            }
        }
        Text(if (choosingMain) "Choose main chat" else "Select chats", Modifier.align(Alignment.CenterHorizontally),
            color = look.text, style = Type.threadTitle)
        LazyColumn {
            items(if (choosingMain) choices else chats, key = { it.str("thread") }) { row ->
                val id = row.str("thread")
                val checked = id in selected
                val enabled = if (choosingMain) picked.size >= 2 else main == null || row.str("chat_role") != "main" || checked
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp).press(enabled) {
                        if (choosingMain) {
                            val children = picked.map { it.str("thread") }.filter { it != id }
                            gateway.ask("group_chats", "thread" to id, "chats" to org.json.JSONArray(children))
                            change(null)
                        } else change(if (checked) selected - id else selected + id)
                    }.semantics { this.selected = checked && !choosingMain },
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    if (!choosingMain) Icon(if (checked) "circle-check" else "circle", 18.dp, look.quiet)
                    Text(row.str("title"), color = if (enabled) look.text else look.faint, style = Type.threadTitle)
                }
            }
        }
    }
}

@Composable
private fun ThreadRow(
    gateway: Gateway,
    acts: Acts,
    row: JSONObject,
    pins: Boolean,
    active: Boolean,
    selectChat: () -> Unit,
    choose: () -> Unit
) {
    val look = LocalLook.current
    val depth = row.optInt("depth")
    val isTop = depth == 0
    val goesOn = row.bool("goes_on")
    val height = if (isTop) Size.thread else Size.subthread
    val around = if (isTop) 4.dp else 1.dp
    val below = if (isTop && goesOn) 0.dp else around
    val bold = row.bool("for_you")
    val state = row.str("state")
    var menu by remember { mutableStateOf(false) }
    Box(Modifier.padding(top = Size.betweenThreads, bottom = if (isTop || goesOn) 0.dp else Size.belowFamily)) {
        Row(
            Modifier.height(height - around + below).fillMaxWidth()
                .combinedClickable(
                    interactionSource = remember { MutableInteractionSource() }, indication = null,
                    onClick = choose, onLongClick = { menu = true }
                ).semantics { stateDescription = row.str("says") }
                .padding(top = around, bottom = below).pick(active, look, Rounded.control)
                .padding(start = if (row.isNull("group_folded")) Edge.icon + Edge.indent * depth else Size.row, end = 7.dp).fillMaxHeight(),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    row.str("title"), Modifier.weight(1f, fill = false),
                    color = if (active || bold) look.text else if (isTop) look.thread else look.quiet,
                    style = if (bold) Type.threadTitle.copy(fontWeight = FontWeight.SemiBold) else Type.threadTitle,
                    maxLines = 1, overflow = TextOverflow.Ellipsis
                )
                if (row.bool("can_fold")) FoldButton(row) {
                    gateway.ask("fold", "thread" to row.str("thread"), "folded" to !row.bool("folded"))
                }
            }
            Beside(row.str("beside"))
            if (row.str("detail").isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(4.dp),
                verticalAlignment = Alignment.CenterVertically) {
                row.obj("pr")?.let { PullRequestIcon(it) }
                Beside(row.str("detail"))
            }
            if (pins && isTop && state == "quiet") Box(Modifier.width(Size.icon), contentAlignment = Alignment.Center) {
                Icon("pin", 12.dp, look.faint)
            } else if (state != "quiet") StateMark(state, row.bool("working"))
        }
        if (!isTop) Icon(
            "bent-line", color = look.branch,
            modifier = Modifier.padding(start = Edge.icon + Edge.indent * (depth - 1) + 1.dp, top = (height - Size.icon) / 2)
        )
        if (!row.isNull("group_folded")) {
            val folded = row.bool("group_folded")
            IconButton(if (folded) "chevron-right" else "chevron-down",
                (if (folded) "Expand " else "Collapse ") + row.str("title")) {
                gateway.ask("toggle_group", "thread" to row.str("thread"), "folded" to !folded)
            }
        }
        ThreadMenu(gateway, acts, row, menu, selectChat) { menu = false }
    }
}

@Composable
private fun FoldButton(row: JSONObject, fold: () -> Unit) {
    val folded = row.bool("folded")
    val angle by animateFloatAsState(
        if (folded) -90f else 0f,
        tween(if (LocalStill.current) 0 else Motion.quick, easing = Motion.curve)
    )
    Box(
        Modifier.width(Edge.aroundArrow).fillMaxHeight().press(action = fold).semantics {
            contentDescription = "Subthreads of ${row.str("title")}"
            stateDescription = if (folded) "Folded" else "Unfolded"
        },
        contentAlignment = Alignment.Center
    ) {
        Icon("chevron-down", Edge.arrow, LocalLook.current.faint, Modifier.rotate(angle))
    }
}

@Composable
private fun Beside(words: String, modifier: Modifier = Modifier.widthIn(max = 96.dp)) {
    if (words.isNotEmpty()) Text(words, modifier, color = LocalLook.current.faint,
        style = Type.besideTitle, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

@Composable
private fun Result(row: JSONObject, choose: () -> Unit) {
    val look = LocalLook.current
    Row(
        Modifier.fillMaxWidth().heightIn(min = Size.thread).press(action = choose).padding(horizontal = 7.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        if (!row.isNull("icon")) Icon(row.str("icon")) else StateMark(row.str("state"), row.bool("working"))
        val title = @Composable { modifier: Modifier ->
            Text(row.str("title"), modifier, color = if (row.bool("archived")) look.quiet else look.text,
                style = Type.threadTitle, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (LocalDensity.current.isLargeText) Column(Modifier.weight(1f).padding(vertical = 5.dp)) {
            title(Modifier)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Beside(row.str("detail"), Modifier.weight(1f, fill = false))
                Beside(row.str("age"), Modifier)
            }
        } else {
            title(Modifier.weight(1f))
            Beside(row.str("detail"))
            Beside(row.str("age"))
        }
    }
}

@Composable
private fun SidebarMark(active: Boolean, mark: @Composable () -> Unit) {
    val look = LocalLook.current
    Box(
        Modifier.offset(x = 8.dp, y = (-8).dp).size(11.dp)
            .background(if (active) look.pick else look.rail, CircleShape),
        contentAlignment = Alignment.Center
    ) { mark() }
}

@Composable
private fun ReachabilityButton(name: String, waiting: Int, active: Boolean, action: () -> Unit) {
    val look = LocalLook.current
    Row(
        Modifier.offset(x = 7.dp).pick(active, look).press(action = action)
            .clearAndSetSemantics {
                contentDescription = if (waiting > 0) "$name, $waiting waiting" else name
                selected = active
            }
            .sizeIn(minWidth = Size.row, minHeight = Size.row).padding(horizontal = if (waiting > 0) 8.dp else 0.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally)
    ) {
        Box(contentAlignment = Alignment.Center) {
            Icon("unplug", Size.iconAlone, color = if (active) look.text else look.quiet)
            SidebarMark(active) { StateMark("failed") }
        }
        if (waiting > 0) {
            Text(waiting.toString(), style = Type.besideTitle.copy(fontFeatureSettings = "tnum"), color = look.quiet)
        }
    }
}
