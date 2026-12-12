// SPDX-License-Identifier: GPL-3.0+
package com.armsx2.ui.retro

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import com.armsx2.i18n.str
import com.armsx2.retro.RetroSystem
import com.armsx2.ui.common.ArmsBackdrop
import com.armsx2.ui.common.ArmsTopBar
import com.armsx2.ui.common.GlassPanel
import com.armsx2.ui.common.RoundAction
import com.armsx2.ui.settings.ControllerAutoScroll
import com.armsx2.ui.settings.controllerFocusable

/**
 * Juegos de Super Nintendo y Nintendo 64, que se abren con RetroArch (módulo :retroarch).
 * Las ROMs se quedan en la carpeta del usuario; al abrir una se copia a la carpeta de
 * RetroArch, porque su actividad nativa necesita una ruta de fichero.
 */
@Composable
fun RetroScreen(onBack: () -> Unit, viewModel: RetroViewModel = viewModel()) {
    val state = viewModel.state.value
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) viewModel.setFolder(uri)
    }
    val pickerError = str("retro.error.picker")
    val scroll = rememberScrollState()
    ControllerAutoScroll(scroll)
    ArmsBackdrop {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .verticalScroll(scroll)
                .padding(horizontal = 8.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            ArmsTopBar(
                title = str("retro.title"),
                leading = { RoundAction("←", str("action.back"), onBack) },
                horizontalPadding = 0.dp,
            )
            Text(
                str("retro.intro"),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 6.dp),
            )
            GlassPanel(Modifier.fillMaxWidth()) {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(str("retro.folder"), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    Text(
                        state.folder?.lastPathSegment?.substringAfterLast(':') ?: str("retro.folder.none"),
                        style = MaterialTheme.typography.bodyMedium,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        ActionButton(
                            if (state.folder == null) str("retro.folder.pick") else str("retro.folder.change"),
                            "retro.folder.pick",
                        ) {
                            // Algunos sistemas no tienen selector de carpetas (DocumentsUI desactivado).
                            runCatching { picker.launch(null) }
                                .onFailure { viewModel.showError(pickerError) }
                        }
                        if (state.folder != null) {
                            ActionButton(str("retro.scan"), "retro.scan", enabled = !state.scanning, onClick = viewModel::rescan)
                        }
                        ActionButton(str("retro.openMenu"), "retro.menu", onClick = viewModel::openRetroArch)
                    }
                    if (state.scanning) LinearProgressIndicator(Modifier.fillMaxWidth())
                }
            }
            state.opening?.let {
                Text(
                    str("retro.opening").format(it),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.padding(horizontal = 6.dp),
                )
                LinearProgressIndicator(Modifier.fillMaxWidth().padding(horizontal = 6.dp))
            }
            if (state.folder != null && !state.scanning && state.roms.isEmpty()) {
                Text(
                    str("retro.empty"),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 6.dp),
                )
            }
            for (system in RetroSystem.entries) {
                val roms = state.roms.filter { it.system == system }
                if (roms.isEmpty()) continue
                GlassPanel(Modifier.fillMaxWidth(), contentPadding = 12.dp) {
                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(
                            "${system.label} · ${roms.size}",
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.padding(bottom = 6.dp),
                        )
                        for (rom in roms) RomRow(rom, enabled = state.opening == null) { viewModel.play(rom) }
                    }
                }
            }
            Spacer(Modifier.height(12.dp))
        }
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
private fun ActionButton(label: String, id: String, enabled: Boolean = true, onClick: () -> Unit) {
    OutlinedButton(
        onClick = onClick,
        enabled = enabled,
        shape = RoundedCornerShape(12.dp),
        modifier = Modifier.controllerFocusable(if (enabled) id else null, RoundedCornerShape(12.dp), onConfirm = onClick),
    ) { Text(label) }
}

@Composable
private fun RomRow(rom: RetroRom, enabled: Boolean, onClick: () -> Unit) {
    val shape = RoundedCornerShape(12.dp)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .controllerFocusable(if (enabled) "retro.rom.${rom.uri}" else null, shape, onConfirm = onClick)
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 8.dp, vertical = 10.dp),
    ) {
        Text("▶", color = MaterialTheme.colorScheme.primary)
        Spacer(Modifier.width(12.dp))
        Text(rom.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
        Text(
            "%.1f MB".format(rom.size / 1048576.0),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
