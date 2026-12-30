import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/theme/tokens.dart';
import '../../shared/widgets/artwork.dart';
import '../../src/rust/api/core_api.dart';
import 'library_page.dart';

class AlbumsGridPage extends StatefulWidget {
  final AetherAppState state;

  const AlbumsGridPage({super.key, required this.state});

  @override
  State<AlbumsGridPage> createState() => _AlbumsGridPageState();
}

class _AlbumsGridPageState extends State<AlbumsGridPage> {
  List<FfiAlbumRow> _albums = [];
  int _total = 0;
  int _sort = 0; // 0=Title, 1=YearDesc, 2=AddedDesc
  int _lastLibVer = -1;
  FfiAlbumRow? _selectedAlbum;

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
      final page = await listAlbums(sort: _sort, start: 0, count: 256);
      if (mounted) {
        setState(() {
          _total = page.total;
          _albums = page.items;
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
    final sel = _selectedAlbum;
    if (sel != null) {
      return LibraryPage(
        state: widget.state,
        scopeKind: 2,
        scopeId: sel.id,
        title: sel.title,
        onBack: () => setState(() => _selectedAlbum = null),
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 18, 20, 12),
          child: Row(
            children: [
              Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text('Альбомы', style: Theme.of(context).textTheme.titleLarge),
                  Text('$_total альбомов', style: Theme.of(context).textTheme.bodySmall),
                ],
              ),
              const Spacer(),
              for (final (code, label) in [
                (0, 'Название'),
                (1, 'Год'),
                (2, 'Недавние'),
              ])
                Padding(
                  padding: const EdgeInsets.only(left: 8),
                  child: ChoiceChip(
                    label: Text(label, style: const TextStyle(fontSize: 12)),
                    selected: _sort == code,
                    onSelected: (s) {
                      if (s && _sort != code) {
                        _sort = code;
                        _load();
                      }
                    },
                  ),
                ),
            ],
          ),
        ),
        const Divider(height: 1),
        Expanded(
          child: _albums.isEmpty
              ? const Center(
                  child: Text(
                    'Альбомы появятся после сканирования локальных папок',
                    style: TextStyle(color: AetherColors.textSecondary),
                  ),
                )
              : GridView.builder(
                  padding: const EdgeInsets.all(20),
                  gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
                    maxCrossAxisExtent: 196,
                    mainAxisSpacing: 16,
                    crossAxisSpacing: 16,
                    childAspectRatio: 0.78,
                  ),
                  itemCount: _albums.length,
                  itemBuilder: (context, idx) {
                    final a = _albums[idx];
                    return InkWell(
                      borderRadius: BorderRadius.circular(10),
                      onTap: () => setState(() => _selectedAlbum = a),
                      child: Container(
                        padding: const EdgeInsets.all(10),
                        decoration: BoxDecoration(
                          color: AetherColors.surface,
                          borderRadius: BorderRadius.circular(10),
                          border: Border.all(color: AetherColors.border, width: 0.7),
                        ),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Expanded(
                              child: Center(
                                child: AspectRatio(
                                  aspectRatio: 1,
                                  child: ArtworkThumb(
                                    filePath: widget.state.resolveCachePath(a.artworkThumb),
                                    size: 160,
                                    radius: 8,
                                  ),
                                ),
                              ),
                            ),
                            const SizedBox(height: 8),
                            Text(
                              a.title,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                fontSize: 13.5,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                            const SizedBox(height: 2),
                            Text(
                              '${a.artistName ?? 'Неизвестный'}'
                              '${a.year != null ? ' • ${a.year}' : ''}',
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                fontSize: 12,
                                color: AetherColors.textSecondary,
                              ),
                            ),
                          ],
                        ),
                      ),
                    );
                  },
                ),
        ),
      ],
    );
  }
}
