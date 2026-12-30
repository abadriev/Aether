import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/theme/tokens.dart';
import '../../shared/widgets/artwork.dart';
import '../../src/rust/api/core_api.dart';
import 'library_page.dart';

class ArtistsPage extends StatefulWidget {
  final AetherAppState state;

  const ArtistsPage({super.key, required this.state});

  @override
  State<ArtistsPage> createState() => _ArtistsPageState();
}

class _ArtistsPageState extends State<ArtistsPage> {
  List<FfiArtistRow> _artists = [];
  int _total = 0;
  int _lastLibVer = -1;
  FfiArtistRow? _selected;

  @override
  void initState() {
    super.initState();
    widget.state.addListener(_onState);
    _load();
  }

  void _onState() {
    if (widget.state.isReady && widget.state.libraryVersion != _lastLibVer) {
      _load();
    }
  }

  Future<void> _load() async {
    if (!widget.state.isReady) return;
    _lastLibVer = widget.state.libraryVersion;
    try {
      final page = await listArtists(start: 0, count: 256);
      if (mounted) {
        setState(() {
          _total = page.total;
          _artists = page.items;
        });
      }
    } catch (_) {}
  }

  @override
  void dispose() {
    widget.state.removeListener(_onState);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final sel = _selected;
    if (sel != null) {
      return LibraryPage(
        state: widget.state,
        scopeKind: 3,
        scopeId: sel.id,
        title: sel.name,
        onBack: () => setState(() => _selected = null),
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 18, 20, 12),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text('Исполнители', style: Theme.of(context).textTheme.titleLarge),
              Text('$_total исполнителей', style: Theme.of(context).textTheme.bodySmall),
            ],
          ),
        ),
        const Divider(height: 1),
        Expanded(
          child: _artists.isEmpty
              ? const Center(
                  child: Text(
                    'Исполнители появятся после сканирования локальных папок',
                    style: TextStyle(color: AetherColors.textSecondary),
                  ),
                )
              : ListView.builder(
                  itemCount: _artists.length,
                  itemExtent: 60,
                  itemBuilder: (context, i) {
                    final ar = _artists[i];
                    return ListTile(
                      leading: ArtworkThumb(
                        filePath: widget.state.resolveCachePath(ar.artworkThumb),
                        size: 40,
                        radius: 20,
                      ),
                      title: Text(ar.name),
                      subtitle: Text(
                        '${ar.trackCount} треков',
                        style: const TextStyle(color: AetherColors.textSecondary),
                      ),
                      trailing: const Icon(
                        Icons.chevron_right_rounded,
                        color: AetherColors.textMuted,
                      ),
                      onTap: () => setState(() => _selected = ar),
                    );
                  },
                ),
        ),
      ],
    );
  }
}
