package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.aikawa9376.tsumugi.core.MachineEntry
import io.github.aikawa9376.tsumugi.core.SkillEntryView
import io.github.aikawa9376.tsumugi.core.SkillOriginKind
import kotlinx.coroutines.launch

/**
 * Every screen of the Skills page, one composition so that what was read and typed lives while the page is in
 * front and Back steps between its screens. The page reads when it comes in front and when the connection it
 * is in front of changes, and stops when it goes.
 */
@Composable
internal fun SkillsSettings(
    route: SettingsRoute,
    machine: MachineEntry,
    source: SettingsSource?,
    controller: SkillsController,
    onNavigate: (SettingsRoute) -> Unit,
    modifier: Modifier = Modifier,
) {
    val state by controller.state.collectAsStateWithLifecycle()
    LaunchedEffect(source) { controller.opened(source) }
    DisposableEffect(controller) { onDispose { controller.left() } }
    val unavailable = state.unavailable(machine.name, source)
    when (route) {
        SettingsRoute.Skills -> SkillsListPage(state, source, unavailable, controller, onNavigate, modifier)
        is SettingsRoute.SkillText -> SkillTextPage(route, state, source, unavailable, controller, onNavigate, modifier)
        SettingsRoute.SkillAdd -> SkillAddPage(state, source, unavailable, controller, onNavigate, modifier)
        is SettingsRoute.SkillUpdate -> SkillConfirmPage(state, source, unavailable, controller, onNavigate, modifier, route.from)
        SettingsRoute.SkillConfirm -> SkillConfirmPage(state, source, unavailable, controller, onNavigate, modifier)
        else -> Unit
    }
}

@Composable
private fun SkillsBanners(state: SkillsState, source: SettingsSource?, unavailable: String?, controller: SkillsController) {
    val reload = if (source != null) ({ controller.reload(source) }) else null
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        ManageStatusBanners(
            unavailable = unavailable,
            loading = state.load == SkillsLoad.Loading,
            failed = (state.load as? SkillsLoad.Failed)?.why,
            onRetry = reload,
        )
        state.change?.let {
            Text(it + "…", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            LinearProgressIndicator(Modifier.fillMaxWidth())
        }
        state.notice?.let { ManageNoticeCard(it, onDismiss = controller::dismissNotice, onReload = reload) }
    }
}

// ----------------------------------------------------------------- the list

@Composable
private fun SkillsListPage(
    state: SkillsState,
    source: SettingsSource?,
    unavailable: String?,
    controller: SkillsController,
    onNavigate: (SettingsRoute) -> Unit,
    modifier: Modifier,
) {
    val page = state.page
    val filterField = rememberSyncedTextFieldState(
        key = state.machine,
        text = state.filter.words,
        onUserEdit = { text -> controller.filter { it.copy(words = text) } },
    )
    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "banners") { SkillsBanners(state, source, unavailable, controller) }
        if (page == null) return@LazyColumn
        item(key = "actions") {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = { onNavigate(SettingsRoute.SkillAdd) }, enabled = state.available(source)) { Text("Get a skill") }
                OutlinedButton(
                    onClick = { controller.reload(source) },
                    enabled = source != null && state.load != SkillsLoad.Loading && state.change == null,
                ) { Text("Reload") }
            }
        }
        item(key = "filter") { SkillsFilterBar(state, controller, filterField) }
        val filter = state.filter.copy(words = filterField.text)
        val groups = skillGroups(page, filter)
        if (groups.isEmpty()) {
            item(key = "nothing") {
                Text(
                    if (filter.active) "No skill matches." else "No skills are listed.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        for (group in groups) {
            item(key = "place-${group.place.id}") {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    SectionHeading(group.place.title)
                    if (group.place.folder.isNotEmpty()) {
                        Text(
                            group.place.folder + if (group.place.exists) "" else " (no folder yet)",
                            style = MaterialTheme.typography.bodySmall,
                            fontFamily = FontFamily.Monospace,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    if (group.entries.isEmpty()) {
                        Text("No skills here.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            for (entry in group.entries) {
                item(key = "skill-${entry.place}-${entry.name}") {
                    SkillRow(entry, enabled = state.mayRead(source)) {
                        onNavigate(SettingsRoute.SkillText(entry.place, entry.name))
                    }
                }
            }
        }
        if (page.shipped.isNotEmpty()) {
            item(key = "shipped-heading") {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    SectionHeading("Shipped with Tsumugi")
                    Text(
                        "How each skill Tsumugi brings stands in each place.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    OutlinedButton(onClick = { controller.updateAll(source) }, enabled = state.mayUpdateAll(source)) {
                        Text("Update all")
                    }
                }
            }
            for (skill in page.shipped) {
                item(key = "shipped-${skill.name}") {
                    Surface(
                        shape = MaterialTheme.shapes.small,
                        color = MaterialTheme.colorScheme.surface,
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(skill.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                            if (skill.description.isNotBlank()) {
                                Text(
                                    skill.description,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            for (standing in skill.places) {
                                HorizontalDivider()
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Column(Modifier.weight(1f)) {
                                        Text(standing.placeTitle, style = MaterialTheme.typography.bodyMedium)
                                        Text(
                                            standing.label,
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        )
                                    }
                                    if (standing.canInstall) {
                                        OutlinedButton(
                                            onClick = { controller.installShipped(source, skill.name, standing.place) },
                                            enabled = state.mayInstallShipped(source, standing),
                                        ) { Text("Install") }
                                    }
                                    if (standing.canUpdate) {
                                        OutlinedButton(
                                            onClick = { controller.updateShipped(source, skill.name, standing.place) },
                                            enabled = state.mayUpdateShipped(source, standing),
                                        ) { Text("Update") }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    state.replace?.let { prompt ->
        ManageConfirmDialog(
            title = "Replace the copies you changed?",
            text = prompt.question,
            details = prompt.copies.map { copy ->
                "${copy.skill} — ${copy.placeTitle}" + (copy.reason?.let { ": $it" } ?: "")
            },
            confirmLabel = "Replace",
            dismissLabel = "Keep them",
            onConfirm = { controller.replaceLeft(source) },
            onDismiss = controller::declineReplace,
        )
    }
}

@Composable
private fun SkillsFilterBar(state: SkillsState, controller: SkillsController, filterField: SyncedTextField) {
    val page = state.page ?: return
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        OutlinedTextField(
            state = filterField.state,
            modifier = Modifier.fillMaxWidth(),
            label = { Text("Find a skill") },
            lineLimits = TextFieldLineLimits.SingleLine,
        )
        val origins = page.entries.groupBy { it.origin }.mapValues { (_, entries) -> entries.first().originLabel }
        if (origins.size > 1 || state.filter.origin != null) {
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((origin, label) in origins) {
                    FilterChip(
                        selected = state.filter.origin == origin,
                        onClick = { controller.filter { it.copy(origin = if (it.origin == origin) null else origin) } },
                        label = { Text(label) },
                    )
                }
            }
        }
        if (page.places.size > 1) {
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (place in page.places) {
                    FilterChip(
                        selected = state.filter.place == place.id,
                        onClick = { controller.filter { it.copy(place = if (it.place == place.id) null else place.id) } },
                        label = { Text(place.label) },
                    )
                }
            }
        }
    }
}

@Composable
private fun SkillRow(entry: SkillEntryView, enabled: Boolean, onOpen: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Surface(
        shape = MaterialTheme.shapes.small,
        color = colors.surface,
        border = BorderStroke(1.dp, colors.outlineVariant),
        modifier = Modifier.fillMaxWidth().clickable(enabled = enabled, role = Role.Button, onClick = onOpen),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(entry.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (entry.description.isNotBlank()) {
                Text(
                    entry.description,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.onSurfaceVariant,
                )
            }
            OriginChip(entry)
            entry.note?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant) }
        }
    }
}

@Composable
private fun OriginChip(entry: SkillEntryView) {
    val colors = MaterialTheme.colorScheme
    val broken = entry.origin == SkillOriginKind.BROKEN_LINK
    Surface(
        shape = MaterialTheme.shapes.extraSmall,
        color = if (broken) colors.errorContainer else colors.secondaryContainer,
        contentColor = if (broken) colors.onErrorContainer else colors.onSecondaryContainer,
    ) {
        Text(
            skillOriginLine(entry),
            Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
            style = MaterialTheme.typography.labelSmall,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

// ------------------------------------------------------------ one skill's text

@Composable
private fun SkillTextPage(
    route: SettingsRoute.SkillText,
    state: SkillsState,
    source: SettingsSource?,
    unavailable: String?,
    controller: SkillsController,
    onNavigate: (SettingsRoute) -> Unit,
    modifier: Modifier,
) {
    val scope = rememberCoroutineScope()
    val entry = state.entry(route.place, route.name)
    val gone = state.gone(route.place, route.name)
    LaunchedEffect(source, state.load, route.place, route.name) { controller.preview(source, route.place, route.name) }
    DisposableEffect(route.place, route.name) { onDispose { controller.closePreview() } }
    LaunchedEffect(gone) { if (gone) onNavigate(SettingsRoute.Skills) }
    var deleting by remember { mutableStateOf(false) }
    val shown = state.preview?.takeIf { it.place == route.place && it.name == route.name }

    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "banners") { SkillsBanners(state, source, unavailable, controller) }
        item(key = "where") {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    state.page?.placeTitle(route.place) ?: route.place,
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                entry?.let {
                    Text(it.path, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                    OriginChip(it)
                    it.linkTarget?.let { target -> Text("Points to $target", style = MaterialTheme.typography.bodySmall) }
                    if (it.repository != null) {
                        Text(
                            it.repository + (it.commit?.let { commit -> " @ ${commit.take(12)}" } ?: ""),
                            style = MaterialTheme.typography.bodySmall,
                            fontFamily = FontFamily.Monospace,
                        )
                    }
                    it.note?.let { note -> Text(note, style = MaterialTheme.typography.bodySmall) }
                }
            }
        }
        if (entry?.updatable == true && entry.origin == SkillOriginKind.EXTERNAL) {
            item(key = "check-update") {
                OutlinedButton(
                    onClick = {
                        scope.launch {
                            if (controller.checkUpdate(source, route.place, route.name) == Checked.Proposal) {
                                onNavigate(SettingsRoute.SkillUpdate(route))
                            }
                        }
                    },
                    enabled = state.mayChange(source),
                ) { Text(if (state.checking) "Checking…" else "Check for updates") }
            }
            state.checkError?.let { why -> item(key = "update-error") { InfoCard(why, isError = true) } }
        }
        when (val load = shown?.load) {
            null, PreviewLoad.Loading -> if (unavailable == null) item(key = "loading") { LinearProgressIndicator(Modifier.fillMaxWidth()) }
            is PreviewLoad.Failed -> item(key = "failed") {
                InfoCard(load.why, isError = true, actionLabel = "Retry", onAction = { controller.preview(source, route.place, route.name) })
            }
            is PreviewLoad.Text -> {
                load.notice?.let { notice -> item(key = "cut") { InfoCard(notice) } }
                item(key = "text") {
                    SelectionContainer {
                        Text(load.text, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                    }
                }
            }
        }
        entry?.let {
            item(key = "delete") {
                OutlinedButton(onClick = { deleting = true }, enabled = state.mayDelete(source)) { Text("Delete…") }
            }
        }
    }
    if (deleting && entry != null) {
        ManageConfirmDialog(
            title = entry.delete.title,
            text = entry.delete.consequence,
            confirmLabel = entry.delete.confirmLabel,
            onConfirm = {
                deleting = false
                controller.delete(source, entry)
            },
            onDismiss = { deleting = false },
        )
    }
}

// --------------------------------------------------------------- get a skill

@Composable
private fun SkillAddPage(
    state: SkillsState,
    source: SettingsSource?,
    unavailable: String?,
    controller: SkillsController,
    onNavigate: (SettingsRoute) -> Unit,
    modifier: Modifier,
) {
    val scope = rememberCoroutineScope()
    val fields = checkNotNull(LocalTextFields.current)
    val form = state.form
    val page = state.page
    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "banners") { SkillsBanners(state, source, unavailable, controller) }
        item(key = "search") {
            val queryField = rememberSyncedTextFieldState(
                key = "${state.machine}/skills/query",
                text = form.query,
                externalRevision = form.externalRevision,
                onUserEdit = { text -> controller.form { it.copy(query = text) } },
            )
            val hasQuery by remember(queryField) { derivedStateOf { queryField.state.text.isNotBlank() } }
            val runSearch = {
                queryField.flush { text -> controller.form { it.copy(query = text) } }
                controller.search(source)
            }
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                SectionHeading("Search skills.sh")
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(
                        state = queryField.state,
                        modifier = Modifier.weight(1f),
                        label = { Text("Words") },
                        lineLimits = TextFieldLineLimits.SingleLine,
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                        onKeyboardAction = { runSearch() },
                    )
                    Button(
                        onClick = runSearch,
                        enabled = state.available(source) && hasQuery && !state.search.running,
                    ) { Text("Search") }
                }
                if (state.search.running) LinearProgressIndicator(Modifier.fillMaxWidth())
                state.search.error?.let { InfoCard(it, isError = true) }
                val hits = state.search.hits
                if (hits != null && hits.isEmpty() && !state.search.running && state.search.asked.isNotEmpty()) {
                    Text("Nothing found for “${state.search.asked}”.", style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        state.search.hits.orEmpty().forEach { hit ->
            item(key = "hit-${hit.source}-${hit.name}") {
                Surface(
                    shape = MaterialTheme.shapes.small,
                    color = MaterialTheme.colorScheme.surface,
                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                    modifier = Modifier.fillMaxWidth().clickable(enabled = hit.fetchable, role = Role.Button) {
                        fields.flush()
                        controller.pickHit(hit)
                    },
                ) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(hit.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                        Text(
                            listOfNotNull(hit.source, hit.installs?.let { "$it installs" }).joinToString(" · "),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        hit.unfetchable?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
                    }
                }
            }
        }
        item(key = "form") {
            val sourceField = rememberSyncedTextFieldState(
                key = "${state.machine}/skills/source",
                text = form.source,
                externalRevision = form.externalRevision,
                onUserEdit = { text -> controller.form { it.copy(source = text) } },
            )
            val skillField = rememberSyncedTextFieldState(
                key = "${state.machine}/skills/skill",
                text = form.skill,
                externalRevision = form.externalRevision,
                onUserEdit = { text -> controller.form { it.copy(skill = text) } },
            )
            val referenceField = rememberSyncedTextFieldState(
                key = "${state.machine}/skills/reference",
                text = form.reference,
                externalRevision = form.externalRevision,
                onUserEdit = { text -> controller.form { it.copy(reference = text) } },
            )
            val nameField = rememberSyncedTextFieldState(
                key = "${state.machine}/skills/name",
                text = form.name,
                externalRevision = form.externalRevision,
                onUserEdit = { text -> controller.form { it.copy(name = text) } },
            )
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                SectionHeading("Name a skill")
                OutlinedTextField(
                    state = sourceField.state,
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("owner/repo or a GitHub address") },
                    lineLimits = TextFieldLineLimits.SingleLine,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                )
                OutlinedTextField(
                    state = skillField.state,
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("Skill in the repository (optional)") },
                    lineLimits = TextFieldLineLimits.SingleLine,
                )
                OutlinedTextField(
                    state = referenceField.state,
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("Branch or tag (optional)") },
                    lineLimits = TextFieldLineLimits.SingleLine,
                )
                OutlinedTextField(
                    state = nameField.state,
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("Folder name (optional)") },
                    lineLimits = TextFieldLineLimits.SingleLine,
                )
                Text("Install into", style = MaterialTheme.typography.labelLarge)
                page?.places.orEmpty().forEach { place ->
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 48.dp).selectable(
                            selected = form.target == place.id,
                            role = Role.RadioButton,
                            onClick = { controller.form { it.copy(target = place.id) } },
                        ),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(selected = form.target == place.id, onClick = null)
                        Text(place.title, Modifier.padding(start = 8.dp), style = MaterialTheme.typography.bodyMedium)
                    }
                }
                val hasSource by remember(sourceField) { derivedStateOf { sourceField.state.text.isNotBlank() } }
                Button(
                    onClick = {
                        fields.flush()
                        scope.launch { if (controller.check(source) == Checked.Proposal) onNavigate(SettingsRoute.SkillConfirm) }
                    },
                    enabled = state.mayChange(source) && hasSource && form.target != null,
                ) { Text(if (state.checking) "Checking…" else "Check") }
                if (state.checking) LinearProgressIndicator(Modifier.fillMaxWidth())
                Text(
                    "Checking reads the repository and writes nothing. You confirm before anything is installed.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                state.checkError?.let { InfoCard(it, isError = true) }
            }
        }
        state.choice?.let { choice ->
            item(key = "choice-heading") {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    SectionHeading("Several skills in ${choice.repository}")
                    Text("Choose the one to read.", style = MaterialTheme.typography.bodySmall)
                }
            }
            choice.candidates.forEach { candidate ->
                item(key = "candidate-${candidate.pick}") {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Column(Modifier.weight(1f)) {
                            Text(candidate.name, style = MaterialTheme.typography.bodyLarge)
                            Text(candidate.path, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                        }
                        OutlinedButton(
                            onClick = {
                                fields.flush()
                                scope.launch {
                                    if (controller.check(source, candidate.pick) == Checked.Proposal) {
                                        onNavigate(SettingsRoute.SkillConfirm)
                                    }
                                }
                            },
                            enabled = state.mayCheck(source),
                        ) { Text("Check") }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------- confirmation

@Composable
private fun SkillConfirmPage(
    state: SkillsState,
    source: SettingsSource?,
    unavailable: String?,
    controller: SkillsController,
    onNavigate: (SettingsRoute) -> Unit,
    modifier: Modifier,
    back: SettingsRoute = SettingsRoute.SkillAdd,
) {
    val scope = rememberCoroutineScope()
    val proposal = state.proposal
    Column(modifier) {
        LazyColumn(
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item(key = "banners") { SkillsBanners(state, source, unavailable, controller) }
            if (proposal == null) {
                item(key = "gone") {
                    InfoCard(
                        "This skill is no longer held, because the list was read again or the connection changed. " +
                            "Check it again to see what would be installed.",
                        actionLabel = "Back",
                        onAction = { onNavigate(back) },
                    )
                }
                return@LazyColumn
            }
            val confirmation = proposal.confirmation
            item(key = "title") {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(confirmation.title, style = MaterialTheme.typography.titleMedium)
                    if (proposal.description.isNotBlank()) Text(proposal.description, style = MaterialTheme.typography.bodyMedium)
                }
            }
            item(key = "source") {
                ConfirmFacts(
                    listOfNotNull(
                        "Repository" to confirmation.repository,
                        "Commit" to confirmation.commit,
                        confirmation.reference?.let { "Branch or tag" to it },
                        "Goes to" to confirmation.destination,
                        "Folder" to confirmation.folder,
                    ),
                )
            }
            proposal.updateSummary?.let { summary -> item(key = "changes") { Text(summary) } }
            proposal.blocked?.let { why -> item(key = "blocked") { InfoCard(why, isError = proposal.updateSummary == null) } }
            if (confirmation.conflicts.isNotEmpty()) {
                item(key = "conflicts-heading") { SectionHeading("Conflicts") }
                confirmation.conflicts.forEachIndexed { index, conflict ->
                    item(key = "conflict-$index") {
                        InfoCard(
                            "${conflict.label}: ${conflict.message}" + if (conflict.blocking) " This stops the install." else "",
                            isError = conflict.blocking,
                        )
                    }
                }
            }
            item(key = "files-heading") { SectionHeading("Files to write (${confirmation.files.size}, ${confirmation.total})") }
            confirmation.files.forEachIndexed { index, file ->
                item(key = "file-$index") {
                    Text(file.line, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                }
            }
            item(key = "text-heading") { SectionHeading("SKILL.md") }
            item(key = "text") {
                SelectionContainer {
                    Text(proposal.skillMd, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                }
            }
        }
        HorizontalDivider()
        Surface(color = MaterialTheme.colorScheme.surface, modifier = Modifier.fillMaxWidth()) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextButton(onClick = { onNavigate(back) }) { Text("Back") }
                // The only call to install: it sends the proposal this screen shows, confirmed by this tap.
                Button(
                    onClick = { scope.launch { if (controller.installProposal(source)) onNavigate(SettingsRoute.Skills) } },
                    enabled = state.mayInstallProposal(source),
                ) { Text(if (state.change != null) "Installing…" else proposal?.confirmLabel ?: "Install") }
            }
        }
    }
}

@Composable
private fun ConfirmFacts(facts: List<Pair<String, String>>) {
    Surface(
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            for ((label, value) in facts) {
                Column {
                    Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    SelectionContainer { Text(value, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace) }
                }
            }
        }
    }
}
