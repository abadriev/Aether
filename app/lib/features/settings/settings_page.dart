import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/theme/tokens.dart';
import '../../src/rust/api/core_api.dart';

class SettingsPage extends StatefulWidget {
  final AetherAppState state;

  const SettingsPage({super.key, required this.state});

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  final TextEditingController _pathCtrl = TextEditingController();
  String? _error;

  Future<void> _pickAndAddFolder() async {
    setState(() => _error = null);
    try {
      final chosen = await pickFolder();
      if (chosen != null && chosen.isNotEmpty) {
        await addRoot(path: chosen);
        await widget.state.refreshRoots();
        await scanLibrary(full: false);
      }
    } catch (e) {
      if (mounted) setState(() => _error = e.toString());
    }
  }

  Future<void> _addManualPath() async {
    final path = _pathCtrl.text.trim();
    if (path.isEmpty) return;
    setState(() => _error = null);
    try {
      await addRoot(path: path);
      _pathCtrl.clear();
      await widget.state.refreshRoots();
      await scanLibrary(full: false);
    } catch (e) {
      if (mounted) setState(() => _error = e.toString());
    }
  }

  @override
  void dispose() {
    _pathCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.state,
      builder: (context, _) {
        final scan = widget.state.scanProgress;
        final devices = widget.state.outputDevices;
        final curDev = widget.state.playback.outputDevice;

        return ListView(
          padding: const EdgeInsets.all(24),
          children: [
            Text('Настройки', style: Theme.of(context).textTheme.titleLarge),
            const SizedBox(height: 20),

            // Library Roots section
            _sectionCard(
              title: 'Папки медиатеки',
              subtitle:
                  'Поддерживаются FLAC (приоритет), ALAC, WAV, AIFF, MP3, AAC, OGG Vorbis, Opus, WebM',
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      FilledButton.icon(
                        onPressed: _pickAndAddFolder,
                        icon: const Icon(Icons.create_new_folder_outlined, size: 18),
                        label: const Text('Выбрать папку...'),
                      ),
                      const SizedBox(width: 10),
                      Expanded(
                        child: TextField(
                          controller: _pathCtrl,
                          onSubmitted: (_) => _addManualPath(),
                          decoration: const InputDecoration(
                            hintText: r'Или вставь путь, например D:\Music',
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      OutlinedButton(
                        onPressed: _addManualPath,
                        child: const Text('Добавить'),
                      ),
                    ],
                  ),
                  if (_error != null) ...[
                    const SizedBox(height: 8),
                    Text(
                      _error!,
                      style: const TextStyle(color: AetherColors.danger, fontSize: 12),
                    ),
                  ],
                  const SizedBox(height: 14),
                  if (widget.state.roots.isEmpty)
                    const Text(
                      'Папки не добавлены',
                      style: TextStyle(color: AetherColors.textSecondary),
                    )
                  else
                    for (final root in widget.state.roots)
                      ListTile(
                        dense: true,
                        contentPadding: EdgeInsets.zero,
                        leading: const Icon(
                          Icons.folder_rounded,
                          color: AetherColors.accent,
                        ),
                        title: Text(root.path),
                        trailing: IconButton(
                          tooltip: 'Удалить папку из медиатеки',
                          icon: const Icon(
                            Icons.delete_outline_rounded,
                            size: 18,
                            color: AetherColors.danger,
                          ),
                          onPressed: () async {
                            await removeRoot(rootId: root.id);
                            await widget.state.refreshRoots();
                          },
                        ),
                      ),
                  const SizedBox(height: 12),
                  Row(
                    children: [
                      FilledButton.tonalIcon(
                        onPressed: scan == null
                            ? () => scanLibrary(full: false)
                            : null,
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: const Text('Быстрый скан'),
                      ),
                      const SizedBox(width: 8),
                      OutlinedButton.icon(
                        onPressed: scan == null
                            ? () => scanLibrary(full: true)
                            : null,
                        icon: const Icon(Icons.manage_search_rounded, size: 18),
                        label: const Text('Полный скан'),
                      ),
                      if (scan != null) ...[
                        const SizedBox(width: 12),
                        OutlinedButton(
                          onPressed: () => cancelScan(ticket: scan.ticket),
                          child: const Text('Отменить'),
                        ),
                      ],
                    ],
                  ),
                  if (scan != null) ...[
                    const SizedBox(height: 12),
                    LinearProgressIndicator(
                      value: (scan.total != null && scan.total! > BigInt.zero)
                          ? (scan.scanned.toDouble() / scan.total!.toDouble())
                              .clamp(0.0, 1.0)
                          : null,
                    ),
                    const SizedBox(height: 6),
                    Text(
                      'Сканирование: ${scan.scanned}'
                      '${scan.total != null ? ' / ${scan.total}' : ''}'
                      ' • добавлено: ${scan.added}'
                      ' • обновлено: ${scan.updated}'
                      ' • ошибок: ${scan.failed}',
                      style: const TextStyle(
                        fontSize: 12,
                        color: AetherColors.textSecondary,
                      ),
                    ),
                  ],
                ],
              ),
            ),
            const SizedBox(height: 16),

            // Audio output device
            _sectionCard(
              title: 'Аудиовыход (WASAPI / cpal)',
              subtitle: 'Устройство открывается лениво при воспроизведении и переподключается автоматически',
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: DropdownButtonFormField<String?>(
                          initialValue: devices.any((d) => d.id == curDev)
                              ? curDev
                              : null,
                          decoration: const InputDecoration(
                            labelText: 'Устройство вывода',
                          ),
                          dropdownColor: AetherColors.surfaceElevated,
                          items: [
                            const DropdownMenuItem<String?>(
                              value: null,
                              child: Text('Системное по умолчанию'),
                            ),
                            for (final d in devices)
                              DropdownMenuItem<String?>(
                                value: d.id,
                                child: Text(
                                  d.isDefault ? '${d.name} (по умолчанию)' : d.name,
                                  overflow: TextOverflow.ellipsis,
                                ),
                              ),
                          ],
                          onChanged: (val) => setOutputDevice(deviceId: val),
                        ),
                      ),
                      const SizedBox(width: 8),
                      IconButton(
                        tooltip: 'Обновить список устройств',
                        onPressed: widget.state.refreshOutputDevices,
                        icon: const Icon(Icons.refresh_rounded),
                      ),
                    ],
                  ),
                ],
              ),
            ),
            const SizedBox(height: 16),

            // Runtime diagnostics
            _sectionCard(
              title: 'Диагностика ядра Aether',
              subtitle: 'Rust core + SQLite WAL + FTS5 + Sound Lab DSP',
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    'Старт Rust-ядра: ${widget.state.openMs.toStringAsFixed(1)} ms',
                    style: const TextStyle(color: AetherColors.lossless),
                  ),
                  const SizedBox(height: 4),
                  Text(
                    'Кэш миниатюр и волн: ${widget.state.cacheDir}',
                    style: const TextStyle(
                      fontSize: 12,
                      color: AetherColors.textSecondary,
                    ),
                  ),
                  const SizedBox(height: 6),
                  const Text(
                    'Горячие клавиши: Space (пауза/пуск), Left/Right (±5 с), '
                    'Ctrl+Left/Right (пред/след трек), Ctrl+F (поиск), '
                    'Ctrl+L (Звуковая лаборатория), Ctrl+Q (Очередь)',
                    style: TextStyle(
                      fontSize: 12,
                      color: AetherColors.textSecondary,
                    ),
                  ),
                ],
              ),
            ),
          ],
        );
      },
    );
  }

  Widget _sectionCard({
    required String title,
    required String subtitle,
    required Widget child,
  }) {
    return Container(
      padding: const EdgeInsets.all(18),
      decoration: BoxDecoration(
        color: AetherColors.surface,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: AetherColors.border, width: 0.8),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(title, style: const TextStyle(fontSize: 16, fontWeight: FontWeight.w600)),
          const SizedBox(height: 4),
          Text(
            subtitle,
            style: const TextStyle(fontSize: 12.5, color: AetherColors.textSecondary),
          ),
          const SizedBox(height: 14),
          child,
        ],
      ),
    );
  }
}
