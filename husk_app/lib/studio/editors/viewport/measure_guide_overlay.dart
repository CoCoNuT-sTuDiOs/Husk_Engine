import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:husk_app/ui/husk_theme.dart';

/// One line of the measuring guide, in render pixels, with how long it is in the
/// scene (units, taken as metres). `kind` is "gap", "equal" or "align".
class MeasureLine {
  const MeasureLine(this.from, this.to, this.kind, this.length);

  final Offset from;
  final Offset to;
  final String kind;
  final double length;
}

class MeasureGuidePainter extends CustomPainter {
  MeasureGuidePainter({required this.lines, required this.renderWidth})
    : super(repaint: lines);

  final ValueListenable<List<MeasureLine>> lines;
  final double renderWidth;

  static const Color _alignColour = Color(0xFFE879F9);

  /// 0.2 as "20 cm", 0.075 as "7.5 cm", 1.25 as "1.25 m".
  static String _format(double units) {
    final cm = units * 100;
    if (cm >= 100) return '${units.toStringAsFixed(2)} m';
    final whole = (cm - cm.roundToDouble()).abs() < 0.05;
    return whole ? '${cm.round()} cm' : '${cm.toStringAsFixed(1)} cm';
  }

  @override
  void paint(Canvas canvas, Size size) {
    final scale = size.width / renderWidth;
    for (final line in lines.value) {
      final from = line.from * scale;
      final to = line.to * scale;
      final colour = switch (line.kind) {
        'equal' => HuskColors.success,
        'align' => _alignColour,
        _ => HuskColors.orange,
      };
      final paint = Paint()
        ..color = colour
        ..strokeWidth = 2
        ..strokeCap = StrokeCap.round;
      canvas.drawLine(from, to, paint);
      final along = to - from;
      if (along.distance < 1) continue;
      final direction = along / along.distance;
      final sideways = Offset(-direction.dy, direction.dx) * 7;
      if (line.kind != 'align') {
        canvas.drawLine(from - sideways, from + sideways, paint);
        canvas.drawLine(to - sideways, to + sideways, paint);
      }
      final label = switch (line.kind) {
        'equal' => '= ${_format(line.length)}',
        'align' => 'aligned',
        _ => _format(line.length),
      };
      final text = TextPainter(
        text: TextSpan(
          text: label,
          style: const TextStyle(
            color: Colors.white,
            fontSize: 12,
            fontWeight: FontWeight.w700,
          ),
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      final middle = (from + to) / 2;
      final box = Rect.fromCenter(
        center: middle,
        width: text.width + 12,
        height: text.height + 6,
      );
      canvas.drawRRect(
        RRect.fromRectAndRadius(box, const Radius.circular(5)),
        Paint()..color = HuskColors.canvas.withValues(alpha: 0.88),
      );
      text.paint(canvas, middle - Offset(text.width / 2, text.height / 2));
    }
  }

  @override
  bool shouldRepaint(covariant MeasureGuidePainter oldDelegate) => true;
}