import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:husk_app/studio/state/studio_controller.dart';
import 'package:husk_app/ui/husk_theme.dart';

/// The radius of the roll dial's ring, in panel pixels.
const double kRollDialRadius = 64;

/// How close to the ring (in panel pixels) a pointer has to be to grab it.
const double kRollDialGrab = 11;

/// Draws the roll dial: a glowing ring around the selected joint, at a right
/// angle to its bone, with a tick every 30 degrees. Dragging the ring rolls the
/// joint (see the viewport pane); drawing it changes nothing.
class RollDialPainter extends CustomPainter {
  RollDialPainter({
    required this.studio,
    required this.renderWidth,
    required this.lit,
    required Listenable repaint,
  }) : super(repaint: repaint);

  final StudioController studio;

  // The ring arrives from the engine in render pixels; the panel is shown at a
  // different size, so everything is scaled by this ratio.
  final double renderWidth;

  /// 0 while nothing touches the dial, 1 while the cursor is on its ring, and 2
  /// while it is being turned.
  final ValueListenable<int> lit;

  @override
  void paint(Canvas canvas, Size size) {
    final scale = size.width / renderWidth;
    final ring = studio.rollDialRing(kRollDialRadius / scale);
    if (ring == null || ring.length < 4) return;
    final state = lit.value;
    final points = [
      for (final point in ring) Offset(point.$1 * scale, point.$2 * scale),
    ];

    final path = Path()..moveTo(points.first.dx, points.first.dy);
    for (final point in points.skip(1)) {
      path.lineTo(point.dx, point.dy);
    }

    final ringColor = state == 0
        ? HuskColors.orange
        : Color.lerp(HuskColors.orange, Colors.white, state == 2 ? 0.6 : 0.3)!;

    // A soft glow under a crisp ring.
    canvas.drawPath(
      path,
      Paint()
        ..color = HuskColors.orange.withValues(alpha: state == 0 ? 0.20 : 0.38)
        ..style = PaintingStyle.stroke
        ..strokeWidth = state == 2 ? 18 : 12
        ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 7),
    );
    canvas.drawPath(
      path,
      Paint()
        ..color = ringColor
        ..style = PaintingStyle.stroke
        ..strokeWidth = state == 0 ? 2.5 : 3.5
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round,
    );

    // The middle of the ring, to point the ticks inward.
    var sum = Offset.zero;
    for (final point in points) {
      sum += point;
    }
    final centre = sum / points.length.toDouble();

    // A tick every 30 degrees (every sixth of the 72 points), longer at every
    // quarter turn. The last point repeats the first, so it is left out.
    for (var i = 0; i < points.length - 1; i += 6) {
      final outward = points[i] - centre;
      if (outward.distance < 1) continue;
      final unit = outward / outward.distance;
      final long = i % 18 == 0;
      canvas.drawLine(
        points[i] - unit * (long ? 13 : 7),
        points[i],
        Paint()
          ..color = ringColor.withValues(alpha: long ? 0.95 : 0.6)
          ..strokeWidth = long ? 2.5 : 1.6
          ..strokeCap = StrokeCap.round,
      );
    }

    // While the cursor is on the dial, or turning it, the roll in degrees.
    final bone = studio.selectedBone;
    if (state != 0 && bone != null) {
      final label = TextPainter(
        text: TextSpan(
          text: '${studio.boneRoll(bone).round()}°',
          style: const TextStyle(
            color: Colors.white,
            fontSize: 13,
            fontWeight: FontWeight.w700,
          ),
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      final at = Offset(
        centre.dx - label.width / 2,
        centre.dy + kRollDialRadius + 10,
      );
      final pill = RRect.fromRectAndRadius(
        Rect.fromLTWH(at.dx - 8, at.dy - 3, label.width + 16, label.height + 6),
        const Radius.circular(10),
      );
      canvas.drawRRect(pill, Paint()..color = const Color(0xB3000000));
      canvas.drawRRect(
        pill,
        Paint()
          ..color = ringColor
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.2,
      );
      label.paint(canvas, at);
    }
  }

  @override
  bool shouldRepaint(covariant RollDialPainter oldDelegate) => true;
}