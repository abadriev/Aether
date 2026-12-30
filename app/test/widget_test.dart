import 'package:flutter_test/flutter_test.dart';

import 'package:aether_app/main.dart';

void main() {
  testWidgets('AetherApp renders desktop shell cleanly without overflow', (
    tester,
  ) async {
    await tester.pumpWidget(const AetherApp(autoInitialize: false));
    expect(find.text('Aether'), findsOneWidget);
    expect(find.text('Медиатека'), findsAtLeastNWidgets(1));
    expect(find.text('Альбомы'), findsOneWidget);
    expect(find.text('Исполнители'), findsOneWidget);
    expect(find.text('Поиск'), findsOneWidget);
    expect(find.text('Настройки'), findsOneWidget);
  });
}
