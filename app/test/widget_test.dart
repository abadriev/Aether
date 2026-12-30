import 'package:flutter_test/flutter_test.dart';

import 'package:aether_app/main.dart';

void main() {
  testWidgets('AetherSpikeApp renders frame immediately', (tester) async {
    await tester.pumpWidget(const AetherSpikeApp());
    expect(find.text('Aether — 50k Windowed List Spike'), findsOneWidget);
  });
}
