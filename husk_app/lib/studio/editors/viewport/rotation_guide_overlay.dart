import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:husk_app/ui/husk_theme.dart';

/// One mark on the ring of the rotation guide: where it is on the ring (render
/// pixels) and how far in towards the centre it reaches (a share of the radius).
class RotationTick {
  const RotationTick(this.point, this.length);

  final Offset point;
  final double length;
}

/// What the guide draws while a rotation ring is dragged. All points are in render
/// pixels.
class RotationGuide {
  const RotationGuide({
    required this.axis,
    required this.centre,
    required this.start,
    required this.current,
    required this.ticks,
    required this.degrees,
    required this.snapped,
  });

  /// The axis the object turns about: 0 = X, 1 = Y, 2 = Z.
  final int axis;
  final Offset centre;

  /// Where the turn began and where it is now, on the ring.
  final Offset? start;
  final Offset? current;
  final List<RotationTick> ticks;

  /// How far the object has turned, in degrees.
  final double degrees;

  /// Whether the turn is held on a mark.
  final bool snapped;
}

class RotationGuidePainter extends CustomPainter {
  RotationGuidePainter({required this.guide, required this.renderWidth})
    : super(repaint: guide);

  final ValueListenable<RotationGuide?> guide;
  final double renderWidth;

  static const List<Color> _axisColors = [
    HuskColors.error,
    HuskColors.success,
    HuskColors.blue,
  ];

  @override
  void paint(Canvas canvas, Size size) {
    final value = guide.value;
    if (value == null) return;
    final scale = size.width / renderWidth;
    final centre = value.centre * scale;

    for (final tick in value.ticks) {
      final outer = tick.point * scale;
      final inner = Offset.lerp(outer, centre, tick.length)!;
      canvas.drawLine(
        outer,
        inner,
        Paint()
          ..color = Colors.white.withValues(alpha: tick.length > 0.2 ? 0.9 : 0.55)
          ..strokeWidth = tick.length > 0.2 ? 2.5 : 1.5
          ..strokeCap = StrokeCap.round,
      );
    }

    final start = value.start;
    if (start != null) {
      canvas.drawLine(
        centre,
        start * scale,
        Paint()
          ..color = Colors.white.withValues(alpha: 0.45)
          ..strokeWidth = 1.5,
      );
    }

    final current = value.current;
    if (current == null) return;
    final end = current * scale;
    final colour = value.snapped ? Colors.white : _axisColors[value.axis];
    canvas.drawLine(
      centre,
      end,
      Paint()
        ..color = colour
        ..strokeWidth = 3
        ..strokeCap = StrokeCap.round,
    );
    canvas.drawCircle(end, value.snapped ? 6 : 4, Paint()..color = colour);

    final whole = (value.degrees - value.degrees.roundToDouble()).abs() < 0.05;
    final label = whole
        ? '${value.degrees.round()}°'
        : '${value.degrees.toStringAsFixed(1)}°';
    final text = TextPainter(
      text: TextSpan(
        text: label,
        style: const TextStyle(
          color: Colors.white,
          fontSize: 13,
          fontWeight: FontWeight.w700,
        ),
      ),
      textDirection: TextDirection.ltr,
    )..layout();
    final outward = end - centre;
    final direction = outward.distance < 1e-6
        ? const Offset(0, -1)
        : outward / outward.distance;
    final middle = end + direction * 26;
    final box = Rect.fromCenter(
      center: middle,
      width: text.width + 14,
      height: text.height + 8,
    );
    canvas.drawRRect(
      RRect.fromRectAndRadius(box, const Radius.circular(6)),
      Paint()..color = HuskColors.canvas.withValues(alpha: 0.85),
    );
    text.paint(canvas, middle - Offset(text.width / 2, text.height / 2));
  }

  @override
  bool shouldRepaint(covariant RotationGuidePainter oldDelegate) => true;
}