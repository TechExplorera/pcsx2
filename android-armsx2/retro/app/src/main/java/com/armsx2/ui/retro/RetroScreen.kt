// SPDX-License-Identifier: GPL-3.0+
package com.armsx2.ui.retro

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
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
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import coil.compose.SubcomposeAsyncImage
import com.armsx2.i18n.str
import com.armsx2.retro.RetroSystem
import com.armsx2.ui.common.ArmsBackdrop
import com.armsx2.ui.common.ArmsTopBar
import com.armsx2.ui.common.PadModal
import com.armsx2.ui.common.RoundAction
import com.armsx2.ui.common.SearchField
import com.armsx2.ui.common.SectionTitle
import com.armsx2.ui.home.LibraryKeyboard
import com.armsx2.ui.settings.IntSliderRow
import com.armsx2.ui.settings.SegmentedRow
import com.armsx2.ui.settings.ToggleRow
import com.armsx2.ui.settings.controllerFocusable

/**
 * Biblioteca de Super Nintendo y Nintendo 64, con la misma forma que la de PS2: barra con el
 * número de juegos, búsqueda con el teclado de ARMSX2, cuadrícula o lista con portadas, orden,
 * filtro por sistema y ajustes. Los juegos se abren en RetroArch (módulo :retroarch).
 */
@Composable
fun RetroScreen(onBack: () -> Unit, viewModel: RetroViewModel = viewModel()) {
    val state = viewModel.state.value
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) viewModel.setFolder(uri)
    }
    val pickerError = str("retro.error.picker")
    val pickFolder = {
        // Algunos sistemas no tienen selector de carpetas (DocumentsUI desactivado).
        runCatching { picker.launch(null) }.onFailure { viewModel.showError(pickerError) }
        Unit
    }
    var showSettings by remember { mutableStateOf(false) }
    var showMenu by remember { mutableStateOf(false) }
    val searchPlaceholder = str("retro.search")
    val visible = state.visible
    val grid = state.layout == RetroLayout.Grid
    val gridState = rememberLazyGridState()

    ArmsBackdrop {
        LazyVerticalGrid(
            columns = if (grid) GridCells.Adaptive(150.dp) else GridCells.Fixed(1),
            state = gridState,
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(start = 8.dp, end = 8.dp, bottom = 16.dp),
            horizontalArrangement = Arrangement.spacedBy(9.dp),
            verticalArrangement = Arrangement.spacedBy(if (grid) 12.dp else 8.dp),
        ) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                ArmsTopBar(
                    title = str("retro.title"),
                    subtitle = if (state.scanning) str("games.scanningRoms")
                    else "${str("games.library.totalGames")}: ${state.roms.size}",
                    leading = { RoundAction("←", str("action.back"), onBack) },
                    actions = {
                        RoundAction("↻", str("retro.scan"), viewModel::rescan, framed = false)
                        RoundAction(if (grid) "☷" else "▦", str("games.toolbar.rows"), viewModel::toggleLayout, framed = false)
                        RoundAction("⚙", str("retro.settings"), { showSettings = true }, framed = false)
                        RoundAction("⋮", str("games.toolbar.more"), { showMenu = true }, selected = showMenu, framed = false)
                    },
                    horizontalPadding = 0.dp,
                )
            }
            if (state.folder != null) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    SearchField(
                        value = state.query,
                        onClick = { LibraryKeyboard.open(viewModel.state.value.query, viewModel::setQuery, searchPlaceholder) },
                        placeholder = searchPlaceholder,
                        modifier = Modifier.fillMaxWidth(),
                        onClear = if (state.query.isNotEmpty()) { { viewModel.setQuery("") } } else null,
                    )
                }
                item(span = { GridItemSpan(maxLineSpan) }) {
                    SystemFilter(state, viewModel::setSystem)
                }
            }
            if (state.scanning || state.opening != null) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        state.opening?.let {
                            Text(str("retro.opening").format(it), color = MaterialTheme.colorScheme.primary)
                        }
                        LinearProgressIndicator(Modifier.fillMaxWidth())
                    }
                }
            }
            when {
                state.folder == null -> item(span = { GridItemSpan(maxLineSpan) }) {
                    EmptyMessage(str("retro.folder.none"), str("retro.intro"), str("retro.folder.pick"), pickFolder)
                }
                !state.scanning && state.roms.isEmpty() -> item(span = { GridItemSpan(maxLineSpan) }) {
                    EmptyMessage(str("retro.emptyTitle"), str("retro.empty"), str("retro.folder.change"), pickFolder)
                }
                !state.scanning && visible.isEmpty() -> item(span = { GridItemSpan(maxLineSpan) }) {
                    Text(
                        str("retro.noMatch"),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.fillMaxWidth().padding(24.dp),
                        textAlign = TextAlign.Center,
                    )
                }
            }
            items(visible, key = { it.uri.toString() }) { rom ->
                LaunchedEffect(rom.uri) { viewModel.requestCover(rom) }
                val cover = viewModel.covers[rom.uri.toString()]
                val enabled = state.opening == null
                if (grid) {
                    RomGridCard(rom, cover, enabled) { viewModel.play(rom) }
                } else {
                    RomListCard(rom, cover, enabled) { viewModel.play(rom) }
                }
            }
        }
    }

    if (showMenu) {
        RetroMenu(
            state = state,
            onDismiss = { showMenu = false },
            onPickFolder = { showMenu = false; pickFolder() },
            onOpenRetroArch = { showMenu = false; viewModel.openRetroArch() },
            onSort = { viewModel.setSort(it) },
        )
    }
    if (showSettings) {
        RetroSettingsPanel(viewModel, onDismiss = { showSettings = false }, onOpenRetroArch = {
            showSettings = false
            viewModel.openRetroArch()
        })
    }
    state.error?.let { text ->
        com.armsx2.ui.common.NotifyOverlay(
            title = str("retro.title"),
            message = text,
            onDismiss = viewModel::dismissError,
            idPrefix = "retro.message",
        )
    }
}

@Composable
private fun SystemFilter(state: RetroUiState, onSelect: (RetroSystem?) -> Unit) {
    val counts = remember(state.roms) { state.roms.groupingBy { it.system }.eachCount() }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(vertical = 2.dp)) {
        FilterChip(str("library.category.all") + " · ${state.roms.size}", state.system == null, "retro.filter.all") { onSelect(null) }
        for (system in RetroSystem.entries) {
            FilterChip("${system.label} · ${counts[system] ?: 0}", state.system == system, "retro.filter.${system.id}") { onSelect(system) }
        }
    }
}

@Composable
private fun FilterChip(label: String, selected: Boolean, id: String, onClick: () -> Unit) {
    val shape = RoundedCornerShape(50)
    Surface(
        shape = shape,
        color = if (selected) MaterialTheme.colorScheme.primary.copy(alpha = 0.22f) else MaterialTheme.colorScheme.surface.copy(alpha = 0.6f),
        border = BorderStroke(1.dp, if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline.copy(alpha = 0.42f)),
        modifier = Modifier.clip(shape).controllerFocusable(id, RoundedCornerShape(50), onConfirm = onClick).clickable(onClick = onClick),
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelLarge,
            color = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 8.dp),
        )
    }
}

/** Las cajas de SNES y N64 son apaisadas. */
private const val COVER_ASPECT = 1.38f

@Composable
private fun RomCover(rom: RetroRom, cover: String?, modifier: Modifier, showTitle: Boolean) {
    Box(modifier.clip(RoundedCornerShape(12.dp)), contentAlignment = Alignment.Center) {
        if (cover.isNullOrEmpty()) {
            CoverPlaceholder(rom, showTitle)
        } else {
            SubcomposeAsyncImage(
                model = cover,
                contentDescription = rom.name,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
                loading = { CoverPlaceholder(rom, showTitle) },
                error = { CoverPlaceholder(rom, showTitle) },
            )
        }
    }
}

@Composable
private fun CoverPlaceholder(rom: RetroRom, showTitle: Boolean) {
    Box(
        Modifier.fillMaxSize().background(
            Brush.linearGradient(listOf(MaterialTheme.colorScheme.primaryContainer, MaterialTheme.colorScheme.surfaceVariant)),
        ),
        contentAlignment = Alignment.Center,
    ) {
        if (showTitle) {
            Column(Modifier.padding(8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(
                    rom.name,
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.Bold,
                    color = MaterialTheme.colorScheme.onPrimaryContainer,
                    textAlign = TextAlign.Center,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    rom.system.label,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.66f),
                )
            }
        }
    }
}

@Composable
private fun SystemBadge(system: RetroSystem, modifier: Modifier = Modifier) {
    val color = if (system == RetroSystem.SNES) Color(0xFF8B7CFF) else Color(0xFF48D7F0)
    Text(
        if (system == RetroSystem.SNES) "SNES" else "N64",
        style = MaterialTheme.typography.labelSmall,
        fontWeight = FontWeight.Bold,
        color = Color.White,
        modifier = modifier
            .clip(RoundedCornerShape(6.dp))
            .background(color.copy(alpha = 0.85f))
            .padding(horizontal = 6.dp, vertical = 2.dp),
    )
}

@Composable
private fun RomGridCard(rom: RetroRom, cover: String?, enabled: Boolean, onClick: () -> Unit) {
    val shape = RoundedCornerShape(12.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .controllerFocusable(if (enabled) "retro.rom.${rom.uri}" else null, shape, onConfirm = onClick)
            .clickable(enabled = enabled, onClick = onClick),
    ) {
        Box {
            RomCover(
                rom,
                cover,
                Modifier
                    .fillMaxWidth()
                    .aspectRatio(COVER_ASPECT)
                    .border(1.dp, MaterialTheme.colorScheme.outline.copy(alpha = 0.42f), shape),
                showTitle = true,
            )
            SystemBadge(rom.system, Modifier.align(Alignment.TopEnd).padding(6.dp))
        }
        Spacer(Modifier.height(4.dp))
        Text(
            rom.name,
            style = MaterialTheme.typography.labelSmall,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(horizontal = 2.dp),
        )
    }
}

@Composable
private fun RomListCard(rom: RetroRom, cover: String?, enabled: Boolean, onClick: () -> Unit) {
    val shape = RoundedCornerShape(15.dp)
    Surface(
        shape = shape,
        color = MaterialTheme.colorScheme.surface.copy(alpha = 0.85f),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline.copy(alpha = 0.42f)),
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .controllerFocusable(if (enabled) "retro.rom.${rom.uri}" else null, shape, onConfirm = onClick)
            .clickable(enabled = enabled, onClick = onClick),
    ) {
        Row(Modifier.padding(7.dp), verticalAlignment = Alignment.CenterVertically) {
            RomCover(rom, cover, Modifier.width(76.dp).aspectRatio(COVER_ASPECT), showTitle = false)
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(rom.name, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Spacer(Modifier.height(5.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    SystemBadge(rom.system)
                    Text(
                        "%.1f MB".format(rom.size / 1048576.0),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            Text("▶", color = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(10.dp))
        }
    }
}

@Composable
private fun EmptyMessage(title: String, body: String, action: String, onAction: () -> Unit) {
    Surface(
        shape = RoundedCornerShape(28.dp),
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline.copy(alpha = 0.64f)),
        modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
    ) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            Text(body, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            MenuRow(action, "retro.empty.action", onAction)
        }
    }
}

@Composable
private fun MenuRow(label: String, id: String, onClick: () -> Unit, selected: Boolean = false) {
    val shape = RoundedCornerShape(14.dp)
    Row(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .controllerFocusable(id, shape, onConfirm = onClick)
            .clickable(onClick = onClick)
            .background(if (selected) MaterialTheme.colorScheme.primary.copy(alpha = 0.18f) else MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f))
            .padding(horizontal = 16.dp, vertical = 13.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        if (selected) Text("✓", color = MaterialTheme.colorScheme.primary)
    }
}

@Composable
private fun BottomPanel(key: String, onDismiss: () -> Unit, content: @Composable () -> Unit) {
    val scroll = rememberScrollState()
    PadModal(key = key, onDismiss = onDismiss, alignment = Alignment.BottomCenter, scrollState = scroll) {
        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
            color = MaterialTheme.colorScheme.surface,
            tonalElevation = 2.dp,
        ) {
            Column(
                Modifier.fillMaxWidth().heightIn(max = 560.dp).verticalScroll(scroll).padding(horizontal = 20.dp, vertical = 20.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) { content() }
        }
    }
}

@Composable
private fun RetroMenu(
    state: RetroUiState,
    onDismiss: () -> Unit,
    onPickFolder: () -> Unit,
    onOpenRetroArch: () -> Unit,
    onSort: (RetroSort) -> Unit,
) {
    BottomPanel("retro-menu", onDismiss) {
        SectionTitle(str("retro.title"))
        Spacer(Modifier.height(6.dp))
        MenuRow(if (state.folder == null) str("retro.folder.pick") else str("retro.folder.change"), "retro-menu-folder", onPickFolder)
        MenuRow(str("retro.openMenu"), "retro-menu-retroarch", onOpenRetroArch)
        Spacer(Modifier.height(10.dp))
        SectionTitle(str("retro.sort"))
        Spacer(Modifier.height(6.dp))
        for ((sort, key) in listOf(
            RetroSort.Name to "retro.sort.name",
            RetroSort.System to "retro.sort.system",
            RetroSort.Size to "retro.sort.size",
            RetroSort.Recent to "retro.sort.recent",
        )) {
            MenuRow(str(key), "retro-menu-sort-${sort.name}", { onSort(sort); onDismiss() }, selected = state.sort == sort)
        }
    }
}

@Composable
private fun RetroSettingsPanel(viewModel: RetroViewModel, onDismiss: () -> Unit, onOpenRetroArch: () -> Unit) {
    val s = viewModel.settings.value
    BottomPanel("retro-settings", onDismiss) {
        SectionTitle(str("retro.settings"), str("retro.settings.detail"))
        Spacer(Modifier.height(10.dp))
        Text(str("retro.settings.controls"), style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.primary)
        SegmentedRow(
            label = str("retro.settings.overlay"),
            options = listOf(str("retro.settings.overlay.armsx2"), str("retro.settings.overlay.classic"), str("retro.settings.overlay.none")),
            selectedIndex = s.overlayStyle,
        ) { i -> viewModel.updateSettings { it.copy(overlayStyle = i) } }
        IntSliderRow(
            label = str("retro.settings.opacity"),
            value = s.overlayOpacity,
            min = 10,
            max = 100,
            valueFormatter = { "$it%" },
        ) { v -> viewModel.updateSettings { it.copy(overlayOpacity = v) } }
        ToggleRow(str("retro.settings.hideWithPad"), s.hideOverlayWithGamepad, str("retro.settings.hideWithPad.detail")) { v ->
            viewModel.updateSettings { it.copy(hideOverlayWithGamepad = v) }
        }
        Spacer(Modifier.height(6.dp))
        Text(str("retro.settings.video"), style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.primary)
        SegmentedRow(
            label = str("retro.settings.aspect"),
            options = listOf(str("retro.settings.aspect.core"), "4:3", str("retro.settings.aspect.full")),
            selectedIndex = s.aspect,
        ) { i -> viewModel.updateSettings { it.copy(aspect = i) } }
        ToggleRow(str("retro.settings.integer"), s.integerScale, str("retro.settings.integer.detail")) { v ->
            viewModel.updateSettings { it.copy(integerScale = v) }
        }
        ToggleRow(str("retro.settings.smooth"), s.smooth, str("retro.settings.smooth.detail")) { v ->
            viewModel.updateSettings { it.copy(smooth = v) }
        }
        ToggleRow(str("retro.settings.fps"), s.showFps) { v -> viewModel.updateSettings { it.copy(showFps = v) } }
        Spacer(Modifier.height(6.dp))
        Text(str("retro.settings.saves"), style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.primary)
        ToggleRow(str("retro.settings.autoSave"), s.autoSave, str("retro.settings.autoSave.detail")) { v ->
            viewModel.updateSettings { it.copy(autoSave = v) }
        }
        ToggleRow(str("retro.settings.autoLoad"), s.autoLoad, str("retro.settings.autoLoad.detail")) { v ->
            viewModel.updateSettings { it.copy(autoLoad = v) }
        }
        ToggleRow(str("retro.settings.rewind"), s.rewind, str("retro.settings.rewind.detail")) { v ->
            viewModel.updateSettings { it.copy(rewind = v) }
        }
        Spacer(Modifier.height(10.dp))
        MenuRow(str("retro.settings.more"), "retro-settings-retroarch", onOpenRetroArch)
    }
}
