import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/theme/tokens.dart';
import '../../src/rust/api/core_api.dart';
import '../library/albums_grid.dart';
import '../library/artists_page.dart';
import '../library/library_page.dart';
import '../player/now_playing_page.dart';
import '../player/player_bar.dart';
import '../playlists/playlist_page.dart';
import '../queue/queue_panel.dart';
import '../search/search_page.dart';
import '../settings/settings_page.dart';
import '../sound_lab/sound_lab_panel.dart';

enum _NavSection { library, albums, artists, search, nowPlaying, settings, playlist }

enum _RightPanel { none, queue, soundLab }

class AppShell extends StatefulWidget {
  final AetherAppState state;

  const AppShell({super.key, required this.state});

  @override
  State<AppShell> createState() => _AppShellState();
}

class _AppShellState extends State<AppShell> {
  _NavSection _section = _NavSection.library;
  _RightPanel _rightPanel = _RightPanel.none;
  int? _activePlaylistId;
  final FocusNode _searchFocus = FocusNode();

  Future<void> _createPlaylistDialog() async {
    final ctrl = TextEditingController();
    final name = await showDialog<String>(
      context: context,
      builder: (ctx) => AlertDialog(
        backgroundColor: AetherColors.surface,
        title: const Text('Новый плейлист'),
        content: TextField(
          controller: ctrl,
          autofocus: true,
          decoration: const InputDecoration(hintText: 'Название плейлиста'),
          onSubmitted: (v) => Navigator.of(ctx).pop(v.trim()),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(),
            child: const Text('Отмена'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(ctrl.text.trim()),
            child: const Text('Создать'),
          ),
        ],
      ),
    );
    if (name != null && name.isNotEmpty) {
      final id = await createPlaylist(name: name);
      await widget.state.refreshPlaylists();
      if (mounted) {
        setState(() {
          _activePlaylistId = id;
          _section = _NavSection.playlist;
        });
      }
    }
  }

  KeyEventResult _handleKeyEvent(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent) return KeyEventResult.ignored;

    // Never hijack typing inside TextFields.
    final primaryFocus = FocusManager.instance.primaryFocus;
    if (primaryFocus?.context?.widget is EditableText) {
      return KeyEventResult.ignored;
    }

    final ctrl = HardwareKeyboard.instance.isControlPressed;
    final key = event.logicalKey;

    if (key == LogicalKeyboardKey.space && !ctrl) {
      widget.state.togglePlay();
      return KeyEventResult.handled;
    }
    if (ctrl && key == LogicalKeyboardKey.arrowRight) {
      widget.state.next();
      return KeyEventResult.handled;
    }
    if (ctrl && key == LogicalKeyboardKey.arrowLeft) {
      widget.state.previous();
      return KeyEventResult.handled;
    }
    if (!ctrl && key == LogicalKeyboardKey.arrowRight) {
      widget.state.seekMs(widget.state.currentPositionMs() + 5000);
      return KeyEventResult.handled;
    }
    if (!ctrl && key == LogicalKeyboardKey.arrowLeft) {
      final next = (widget.state.currentPositionMs() - 5000).clamp(0, 1 << 30);
      widget.state.seekMs(next);
      return KeyEventResult.handled;
    }
    if (ctrl && key == LogicalKeyboardKey.keyF) {
      setState(() => _section = _NavSection.search);
      _searchFocus.requestFocus();
      return KeyEventResult.handled;
    }
    if (ctrl && key == LogicalKeyboardKey.keyL) {
      setState(() {
        _rightPanel = _rightPanel == _RightPanel.soundLab
            ? _RightPanel.none
            : _RightPanel.soundLab;
      });
      return KeyEventResult.handled;
    }
    if (ctrl && key == LogicalKeyboardKey.keyQ) {
      setState(() {
        _rightPanel = _rightPanel == _RightPanel.queue
            ? _RightPanel.none
            : _RightPanel.queue;
      });
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  @override
  void dispose() {
    _searchFocus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Focus(
      autofocus: true,
      onKeyEvent: _handleKeyEvent,
      child: Scaffold(
        body: Column(
          children: [
            ListenableBuilder(
              listenable: widget.state,
              builder: (context, _) {
                final err = widget.state.startupError ?? widget.state.lastNotice;
                if (err == null) return const SizedBox.shrink();
                return Container(
                  width: double.infinity,
                  color: AetherColors.danger.withValues(alpha: 0.18),
                  padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
                  child: Row(
                    children: [
                      const Icon(
                        Icons.error_outline_rounded,
                        size: 16,
                        color: AetherColors.danger,
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          err,
                          style: const TextStyle(fontSize: 12.5),
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                        ),
                      ),
                      IconButton(
                        iconSize: 16,
                        onPressed: widget.state.clearNotice,
                        icon: const Icon(Icons.close_rounded),
                      ),
                    ],
                  ),
                );
              },
            ),
            Expanded(
              child: Row(
                children: [
                  _buildSidebar(),
                  Expanded(child: _buildMainContent()),
                  if (_rightPanel == _RightPanel.queue)
                    QueuePanel(
                      state: widget.state,
                      onClose: () => setState(() => _rightPanel = _RightPanel.none),
                    )
                  else if (_rightPanel == _RightPanel.soundLab)
                    SoundLabPanel(
                      state: widget.state,
                      onClose: () => setState(() => _rightPanel = _RightPanel.none),
                    ),
                ],
              ),
            ),
            PlayerBar(
              state: widget.state,
              soundLabOpen: _rightPanel == _RightPanel.soundLab,
              queueOpen: _rightPanel == _RightPanel.queue,
              onToggleSoundLab: () => setState(() {
                _rightPanel = _rightPanel == _RightPanel.soundLab
                    ? _RightPanel.none
                    : _RightPanel.soundLab;
              }),
              onToggleQueue: () => setState(() {
                _rightPanel = _rightPanel == _RightPanel.queue
                    ? _RightPanel.none
                    : _RightPanel.queue;
              }),
              onOpenNowPlaying: () =>
                  setState(() => _section = _NavSection.nowPlaying),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildSidebar() {
    return Container(
      width: 230,
      decoration: const BoxDecoration(
        color: AetherColors.sidebar,
        border: Border(right: BorderSide(color: AetherColors.border)),
      ),
      child: ListenableBuilder(
        listenable: widget.state,
        builder: (context, _) {
          final scan = widget.state.scanProgress;
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(18, 18, 16, 14),
                child: Row(
                  children: [
                    Container(
                      width: 28,
                      height: 28,
                      decoration: BoxDecoration(
                        gradient: const LinearGradient(
                          colors: [AetherColors.accent, AetherColors.lossless],
                        ),
                        borderRadius: BorderRadius.circular(7),
                      ),
                      child: const Icon(
                        Icons.waves_rounded,
                        size: 18,
                        color: Color(0xFF0A0C12),
                      ),
                    ),
                    const SizedBox(width: 10),
                    const Text(
                      'Aether',
                      style: TextStyle(
                        fontSize: 18,
                        fontWeight: FontWeight.w700,
                        letterSpacing: -0.3,
                      ),
                    ),
                  ],
                ),
              ),
              _navTile(
                icon: Icons.library_music_rounded,
                label: 'Медиатека',
                selected: _section == _NavSection.library,
                onTap: () => setState(() => _section = _NavSection.library),
              ),
              _navTile(
                icon: Icons.album_rounded,
                label: 'Альбомы',
                selected: _section == _NavSection.albums,
                onTap: () => setState(() => _section = _NavSection.albums),
              ),
              _navTile(
                icon: Icons.person_rounded,
                label: 'Исполнители',
                selected: _section == _NavSection.artists,
                onTap: () => setState(() => _section = _NavSection.artists),
              ),
              _navTile(
                icon: Icons.search_rounded,
                label: 'Поиск',
                selected: _section == _NavSection.search,
                onTap: () => setState(() => _section = _NavSection.search),
              ),
              const Padding(
                padding: EdgeInsets.fromLTRB(16, 14, 16, 4),
                child: Divider(height: 1),
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 6, 8, 4),
                child: Row(
                  children: [
                    const Expanded(
                      child: Text(
                        'ПЛЕЙЛИСТЫ',
                        style: TextStyle(
                          fontSize: 11,
                          fontWeight: FontWeight.w700,
                          letterSpacing: 0.8,
                          color: AetherColors.textMuted,
                        ),
                      ),
                    ),
                    IconButton(
                      tooltip: 'Создать плейлист',
                      iconSize: 18,
                      onPressed: widget.state.isReady ? _createPlaylistDialog : null,
                      icon: const Icon(Icons.add_rounded),
                    ),
                  ],
                ),
              ),
              Expanded(
                child: ListView(
                  padding: const EdgeInsets.symmetric(horizontal: 8),
                  children: [
                    for (final pl in widget.state.playlists)
                      _navTile(
                        icon: Icons.queue_music_rounded,
                        label: pl.name,
                        badge: '${pl.trackCount}',
                        selected: _section == _NavSection.playlist &&
                            _activePlaylistId == pl.id,
                        onTap: () => setState(() {
                          _activePlaylistId = pl.id;
                          _section = _NavSection.playlist;
                        }),
                      ),
                  ],
                ),
              ),
              if (scan != null)
                Padding(
                  padding: const EdgeInsets.fromLTRB(14, 4, 14, 8),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        'Скан: ${scan.scanned} (+${scan.added})',
                        style: const TextStyle(
                          fontSize: 11,
                          color: AetherColors.accent,
                        ),
                      ),
                      const SizedBox(height: 4),
                      const LinearProgressIndicator(minHeight: 2),
                    ],
                  ),
                ),
              const Divider(height: 1),
              Padding(
                padding: const EdgeInsets.all(8),
                child: _navTile(
                  icon: Icons.settings_rounded,
                  label: 'Настройки',
                  selected: _section == _NavSection.settings,
                  onTap: () => setState(() => _section = _NavSection.settings),
                ),
              ),
            ],
          );
        },
      ),
    );
  }

  Widget _navTile({
    required IconData icon,
    required String label,
    required bool selected,
    required VoidCallback onTap,
    String? badge,
  }) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
      child: Material(
        color: selected ? AetherColors.accentSoft : Colors.transparent,
        borderRadius: BorderRadius.circular(8),
        child: InkWell(
          borderRadius: BorderRadius.circular(8),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
            child: Row(
              children: [
                Icon(
                  icon,
                  size: 18,
                  color: selected
                      ? AetherColors.accent
                      : AetherColors.textSecondary,
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: Text(
                    label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 13.5,
                      fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
                      color: selected
                          ? AetherColors.textPrimary
                          : AetherColors.textSecondary,
                    ),
                  ),
                ),
                if (badge != null)
                  Text(
                    badge,
                    style: const TextStyle(
                      fontSize: 11,
                      color: AetherColors.textMuted,
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildMainContent() {
    switch (_section) {
      case _NavSection.library:
        return LibraryPage(
          state: widget.state,
          onOpenSettings: () => setState(() => _section = _NavSection.settings),
        );
      case _NavSection.albums:
        return AlbumsGridPage(state: widget.state);
      case _NavSection.artists:
        return ArtistsPage(state: widget.state);
      case _NavSection.search:
        return SearchPage(
          state: widget.state,
          searchFocusNode: _searchFocus,
        );
      case _NavSection.nowPlaying:
        return NowPlayingPage(
          state: widget.state,
          onBack: () => setState(() => _section = _NavSection.library),
          onOpenSoundLab: () =>
              setState(() => _rightPanel = _RightPanel.soundLab),
        );
      case _NavSection.settings:
        return SettingsPage(state: widget.state);
      case _NavSection.playlist:
        final pl = widget.state.playlists
            .where((p) => p.id == _activePlaylistId)
            .firstOrNull;
        if (pl == null) {
          return LibraryPage(state: widget.state);
        }
        return PlaylistPage(
          state: widget.state,
          playlist: pl,
          onDeleted: () => setState(() {
            _activePlaylistId = null;
            _section = _NavSection.library;
          }),
        );
    }
  }
}
