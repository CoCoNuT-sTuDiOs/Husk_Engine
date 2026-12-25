import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:husk_app/studio/editors/shapes/shapes_tray.dart';
import 'package:husk_app/studio/editors/tools/tool_column.dart';
import 'package:husk_app/studio/editors/viewport/frame_overlay.dart';

import 'package:husk_app/studio/editors/viewport/brush_cursor_overlay.dart';
import 'package:husk_app/studio/editors/viewport/first_time_hint.dart';
import 'package:husk_app/studio/editors/viewport/gizmo_overlay.dart';
import 'package:husk_app/studio/editors/viewport/weight_brush_bar.dart';
import 'package:husk_app/studio/editors/viewport/maximized_bar.dart';
import 'package:husk_app/studio/editors/viewport/measure_guide_overlay.dart';
import 'package:husk_app/studio/editors/viewport/roll_dial_overlay.dart';
import 'package:husk_app/studio/editors/viewport/rotation_guide_overlay.dart';
import 'package:husk_app/studio/editors/viewport/skeleton_overlay.dart';
import 'package:husk_app/studio/editors/viewport/viewport_tool_strip.dart';
import 'package:husk_app/studio/state/studio_actions.dart';
import 'package:husk_app/studio/state/studio_controller.dart';
import 'package:husk_app/studio/state/viewport_controller.dart';
import 'package:husk_app/ui/husk_theme.dart';
import 'package:husk_app/ui/messages.dart';



/// The viewport: a tool strip on top and the live render filling the rest.
/// The engine renders at the panel's size, so nothing is stretched.
/// Dragging orbits the camera (or poses and moves, depending on the tool),
/// the mouse wheel and the - and = keys zoom, and tapping a joint dot
/// selects it.
class ViewportPane extends StatefulWidget {
  const ViewportPane({super.key, required this.actions});

  final StudioActions actions;

  @override
  State<ViewportPane> createState() => _ViewportPaneState();
}

class _ViewportPaneState extends State<ViewportPane> {
  StudioController get _studio => widget.actions.studio;
  ViewportController get _viewport => widget.actions.viewport;

  int? _textureId;

  // Why the viewport has no picture, when the graphics could not be started.
  String? _graphicsError;

  // The size the engine is rendering at right now, in pixels. The native
  // side starts at 1000 x 1000 until the first resize.
  Size _renderSize = const Size(1000, 1000);
  Size? _requestedSize;
  Timer? _resizeTimer;
  bool _firstResizeDone = false;

  // The joint being dragged with the Select tool (null when the drag orbits
  // the camera), and whether the drag moves the whole character instead.
  BigInt? _draggedJoint;

  // The joint being moved with the Select tool in Edit Mode.
  BigInt? _editedJoint;
  bool _dragMovesCharacter = false;

  // Whether a weight paint stroke is in progress, and where the brush circle
  // is drawn (null until the cursor has been over the viewport).
    bool _painting = false;
      bool _textureStroke = false;
  // Where the paint brush should go next, at most once a frame.
    (Offset, double)? _pendingPaint;
  // The painting that is under way, if any.
  Future<void>? _paintWork;
  final ValueNotifier<Offset?> _brushCursor = ValueNotifier<Offset?>(null);


int? _gizmoAxis;

  // Whether the drag in progress slides the active object over surfaces.
  bool _surfaceDrag = false;
  (double, double, double) _gizmoStart = (0, 0, 0);
  double _gizmoStartParam = 0;

  (double, double, double) _ringStartRotation = (0, 0, 0);
  double _ringPreviousAngle = 0;
  double _ringTotal = 0;

  // The guide drawn while a rotation ring is dragged, and what it is worked out
  // from: the ring's points with the angle of each, the angle the drag began at,
  // the ring's centre and the panel scale, all taken when the drag began.
  final ValueNotifier<RotationGuide?> _rotationGuide =
      ValueNotifier<RotationGuide?>(null);
   List<(double, Offset)> _ringTable = const [];

  // The measuring guide drawn while an arrow is dragged, and the panel scale taken
  // when the drag began.
  final ValueNotifier<List<MeasureLine>> _measureLines =
      ValueNotifier<List<MeasureLine>>(const []);
  double _panScale = 1;   
  double _ringStartAngle = 0;
  Offset _ringCentre = Offset.zero;
  (double, double, double) _scaleStart = (1, 1, 1);
  List<(double, double, double)> _scaleAxes = const [];
  Offset _scaleOrigin = Offset.zero;
  double _scaleRatio = 1;

// The roll dial of the selected joint (Pose Mode): whether a drag is turning
  // it, the joint, the angle the cursor was at last (radians), the turn so far
  // (radians) and the roll the joint had when the drag began (degrees).
  bool _dialDrag = false;
  BigInt? _dialBone;
  double _dialPrevious = 0;
  double _dialTotal = 0;
  double _dialStartRoll = 0;

  // How the dial is lit: 0 not at all, 1 with the cursor on its ring, 2 while it
  // is being turned.
  final ValueNotifier<int> _dialLit = ValueNotifier<int>(0);

  // The arrow to light up: the one under the cursor, or the one dragged.
  final ValueNotifier<int?> _gizmoHighlight = ValueNotifier<int?>(null);

  final ValueNotifier<int> _overlayTick = ValueNotifier<int>(0);
  Timer? _overlayTimer;

  @override
  void initState() {
    super.initState();
    _loadTextureId();
    _overlayTimer = Timer.periodic(
      const Duration(milliseconds: 33),
      (_) => _overlayTick.value++,
    );
  }

  @override
  void dispose() {
    _overlayTimer?.cancel();
    _resizeTimer?.cancel();
    _overlayTick.dispose();
    _gizmoHighlight.dispose();
    _dialLit.dispose();
    _brushCursor.dispose();
  _rotationGuide.dispose();
    _measureLines.dispose();
    super.dispose();
  }

  Future<void> _loadTextureId() async {
        try {
      final id = await _viewport.textureId();
      if (!mounted) return;
      setState(() {
        _textureId = id;
      });
    } on PlatformException catch (error) {
      // The graphics could not be started (no usable GPU, say). Say so in
      // the viewport instead of showing a spinner for ever. The rest of
      // Husk still works.
      if (!mounted) return;
      setState(() {
        _graphicsError = error.message ?? 'The graphics could not be started.';
      });
    }
  }

  void _requestSize(Size paneSize, double pixelRatio) {
    final quality = _studio.quality;
    var width = paneSize.width * pixelRatio * quality.renderScale;
    var height = paneSize.height * pixelRatio * quality.renderScale;
    final longest = math.max(width, height);
    if (longest > quality.maxSide) {
      final shrink = quality.maxSide / longest;
      width *= shrink;
      height *= shrink;
    }
    final wanted = Size(
      width.round().clamp(16, 4096).toDouble(),
      height.round().clamp(16, 4096).toDouble(),
    );
    if (wanted == _requestedSize) return;
    _requestedSize = wanted;
    _resizeTimer?.cancel();
    if (!_firstResizeDone) {
      _firstResizeDone = true;
      _applySize(wanted);
    } else {
      _resizeTimer = Timer(
        const Duration(milliseconds: 150),
        () => _applySize(wanted),
      );
    }
  }

  Future<void> _applySize(Size size) async {
    try {
      await _viewport.resize(size.width.toInt(), size.height.toInt());
    } on PlatformException catch (error) {
      debugPrint('Viewport resize failed: ${error.message}');
      return;
    }
    if (!mounted) return;
    setState(() {
      _renderSize = size;
    });
  }


/// Whether the left button paints weights here: Weight Paint mode, and the
  /// pointer is not on a joint dot (a click on a dot picks that bone).
  bool _paintsAt(Offset pointer, double scale) =>
      _studio.mode == 'texture_paint' ||
      (_studio.mode == 'weight_paint' &&
          _viewport.jointAt(pointer, scale) == null);
  void _paintDown(PointerDownEvent event, double scale) {
        if (event.buttons != kPrimaryMouseButton) return;
    if (!_paintsAt(event.localPosition, scale)) return;
    // The last stroke is still finishing.
    if (_paintWork != null) return;
    _textureStroke = _studio.mode == 'texture_paint';
    final message = _textureStroke
            ? _studio.beginTextureStroke(
            erase: HardwareKeyboard.instance.isControlPressed,
          )
        : _studio.beginPaintStroke(
            erase: HardwareKeyboard.instance.isControlPressed,
            smooth: HardwareKeyboard.instance.isShiftPressed,
          );
    if (message != null) {
      showMessage(context, message);
      return;
    }
    _painting = true;
    _paintAt(event.localPosition, scale);
  }

  void _paintMove(PointerMoveEvent event, double scale) {
    _brushCursor.value = event.localPosition;
    if (_painting && event.buttons == kPrimaryMouseButton) {
      _paintAt(event.localPosition, scale);
    }
  }

  /// One touch of the brush. The radius is in panel pixels; the engine
  /// measures in render pixels.
  void _paintAt(Offset pointer, double scale) {
        if (_textureStroke) {
      _queueTexturePaint(pointer, scale);
      return;
    }
    _studio.paintStep(
      pointer.dx / scale,
      pointer.dy / scale,
      _studio.brushRadius / scale,
    );
  }

    /// Mouse moves arrive faster than paint can be drawn, so only the newest
  /// one is painted each frame. The engine fills in the line between.
  void _queueTexturePaint(Offset pointer, double scale) {
    _pendingPaint = (pointer, scale);
    _paintWork ??= _paintPending();
  }

  Future<void> _paintPending() async {
    while (_pendingPaint != null && mounted) {
      final (pointer, scale) = _pendingPaint!;
      _pendingPaint = null;
      await _studio.textureStep(
        pointer.dx / scale,
        pointer.dy / scale,
        _studio.brushRadius / scale,
      );
    }
    _paintWork = null;
  }

  Future<void> _paintUp() async {
    if (!_painting) return;
    _painting = false;
    if (_textureStroke) {
      await _paintWork;
      _studio.endTextureStroke();
    } else {
      _studio.endPaintStroke();
    }
  }

  /// Dragging with the middle mouse button turns the view; with Shift held
  /// it slides the view instead, as in Blender.
  void _handleMiddleDrag(PointerMoveEvent event, double scale) {
    if (event.buttons != kMiddleMouseButton) return;
    if (HardwareKeyboard.instance.isShiftPressed) {
      _studio.leaveCameraView();
      // Panel pixels to render pixels, which is what the engine measures in.
      _viewport.pan(event.delta.dx / scale, event.delta.dy / scale);
      return;
    }
    // The same radians-per-pixel as the left-button orbit.
    const dragSensitivity = 0.01;
    _studio.leaveCameraView();
    _viewport.orbit(
      event.delta.dx * dragSensitivity,
      -event.delta.dy * dragSensitivity,
    );
  }

  void _handlePointerSignal(PointerSignalEvent event) {
    if (event is PointerScrollEvent) {
      // Scrolling down moves the camera away, scrolling up brings it closer.
      _studio.leaveCameraView();
      _viewport.zoom(event.scrollDelta.dy > 0 ? 1.08 : 1 / 1.08);
    }
  }

void _handleTap(TapUpDetails details, double scale) {
    // A tap on the roll dial's ring does nothing: it must not let go of the
    // joint. A tap on a joint dot still picks that joint.
    if (_studio.mode == 'pose' &&
        _viewport.jointAt(details.localPosition, scale) == null &&
        _onDial(details.localPosition, scale)) {
      return;
    }
    if (_studio.grabbing) {
      _studio.confirmGrab();
      return;
    }
    // In Pose Mode, or while placing bones (to pick a parent), tapping a joint
    // dot selects it. In Object Mode the joints cannot be selected.
    final jointsOn =
        _studio.mode == 'pose' ||
        _studio.mode == 'edit' ||
        _studio.mode == 'weight_paint' ||
        _studio.tool == StudioTool.placeBones;
    final hit =
        jointsOn ? _viewport.jointAt(details.localPosition, scale) : null;
    if (hit != null) {
      _studio.selectBone(hit);
      return;
    }


    if (_studio.mode == 'texture_paint') return;
    if (_studio.mode == 'weight_paint') {
      // The brush owns the left button here: a click that is not on a joint
      // dot was a brush touch.
      return;
    }
    if (_studio.tool == StudioTool.placeBones) {
      showMessage(
        context,
        _studio.placeBoneAt(
          details.localPosition.dx / scale,
          details.localPosition.dy / scale,
        ),
      );
    } else {
      _studio.selectBone(null);
      // Edit Mode stays on the object being edited: a click on empty space
      // only lets go of the selected joint.
      if (_studio.mode == 'edit') return;
      if (_studio.tool == StudioTool.select ||
          _studio.tool == StudioTool.moveObject ||
          _studio.tool == StudioTool.rotateObject ||
          _studio.tool == StudioTool.scaleObject) {
        final picked = _studio.selectObjectAt(
          details.localPosition.dx / scale,
          details.localPosition.dy / scale,
        );
        // TEMPORARY feedback until the outliner shows the selection.
        if (picked != null) showMessage(context, 'Selected object $picked');
      }
    }
  }

void _handlePanStart(DragStartDetails details, double scale) {
  _panScale = scale;
    if (_studio.tool == StudioTool.moveObject) _viewport.beginMoveGuides();
    if (_studio.grabbing) return;
    _draggedJoint = null;
    _dragMovesCharacter = false;
    _gizmoAxis = null;
    switch (_studio.tool) {
      case StudioTool.move:
        _dragMovesCharacter = true;
      case StudioTool.select:
         // Only Pose Mode poses joints; in Object Mode a drag orbits.
        final joint = _studio.mode == 'pose'
            ? _viewport.jointAt(details.localPosition, scale)
            : null;
            // The roll dial: a drag that starts on its ring (and not on a joint dot)
        // turns the joint. Any other drag poses or orbits as before.
        if (joint == null) _beginDialDrag(details.localPosition, scale);
      _draggedJoint = joint;
        // Edit Mode moves the joint itself, in the rest pose, instead.
        if (_studio.mode == 'edit') {
          final edited = _viewport.jointAt(details.localPosition, scale);
          _editedJoint = edited;
          if (edited != null) _studio.selectBone(edited);
        }
        // A root joint has no parent to swing around: dragging it moves
        // the whole character.
        _dragMovesCharacter = joint != null && _viewport.isRoot(joint);
      case StudioTool.placeBones:
        break; // Dragging orbits the camera.
      case StudioTool.moveObject:
        // A drag that starts on an arrow moves the object; anywhere else
        // it orbits the camera.
     _beginGizmoDrag(details.localPosition, scale);
        if (_gizmoAxis == null) _beginSurfaceDrag(details.localPosition, scale);
      case StudioTool.rotateObject:
        // Likewise for a ring: on it, the object turns; elsewhere, orbit.
        _beginRingDrag(details.localPosition, scale);
      case StudioTool.scaleObject:
        // And for a scale handle.
        _beginScaleDrag(details.localPosition, scale);
    }
  }

  void _handlePanUpdate(DragUpdateDetails details, double scale) {
    final x = details.localPosition.dx / scale;
    final y = details.localPosition.dy / scale;
    if (_painting) return;
    if (_dialDrag) {
      _updateDialDrag(x, y);
      return;
    }
    if (_studio.grabbing) {
      _studio.grabTo(x, y);
      return;
    }
    final edited = _editedJoint;
    if (edited != null) {
      _studio.moveJoint(edited, x, y);
      return;
    }
    if (_surfaceDrag) {
      _updateSurfaceDrag(details.localPosition, scale);
      return;
    }
    if (_gizmoAxis != null) {
      _updateGizmoDrag(x, y);
      return;
    }
    if (_dragMovesCharacter) {
      _viewport.moveCharacter(x, y);
      return;
    }
    final joint = _draggedJoint;
    if (joint == null) {
      // Degrees-per-pixel-dragged, converted to radians for the engine.
      const dragSensitivity = 0.01;
      _studio.leaveCameraView();
      _viewport.orbit(
        details.delta.dx * dragSensitivity,
        -details.delta.dy * dragSensitivity,
      );
      return;
    }
    _viewport.dragJoint(joint, x, y, ik: _studio.ikMode);
  }

/// With Snap on, a drag that starts on the active object (not on an arrow)
  /// slides it over the surfaces under the cursor instead of orbiting.
  void _beginSurfaceDrag(Offset pointer, double scale) {
    if (!_studio.snapToSurface || _studio.activeLocked) return;
    final hit = _viewport.surfaceAt(pointer, scale, skipActive: false);
    if (hit == null || hit.object != _studio.objectList.$2) return;
    _surfaceDrag = true;
  }

  void _updateSurfaceDrag(Offset pointer, double scale) {
// Over empty space the object stays where it last was.
    _studio.snapActiveToSurface(pointer.dx / scale, pointer.dy / scale);
  }

  /// Starts a drag on a gizmo arrow if the pointer is on one; otherwise  /// the drag orbits the camera as usual.
  void _beginGizmoDrag(Offset pointer, double scale) {
    // A locked object has no handles, so the drag orbits instead.
    if (_studio.activeLocked) return;
    final position = _studio.activeTransform.position;
    final axis = _viewport.gizmoAxisAt(pointer, position, scale, kGizmoLength);
    if (axis == null) return;
    final param = _viewport.axisParam(
      position,
      axis,
      pointer.dx / scale,
      pointer.dy / scale,
    );
    if (param == null) return;
    _gizmoAxis = axis;
    _gizmoStart = position;
    _gizmoStartParam = param;
    _gizmoHighlight.value = axis;
  }

  /// Starts a drag on a rotation ring if the pointer is on one and the ring
  /// can be read (a ring seen exactly edge-on cannot); otherwise the drag
  /// orbits the camera as usual.
  void _beginRingDrag(Offset pointer, double scale) {
    if (_studio.activeLocked) return;
    final position = _studio.activeTransform.position;
    final axis = _viewport.gizmoRingAt(
      pointer,
      position,
      scale,
      kGizmoRingRadius,
    );
    if (axis == null) return;
    final angle = _viewport.ringAngle(
      position,
      axis,
      pointer.dx / scale,
      pointer.dy / scale,
    );
    if (angle == null) return;
    _gizmoAxis = axis;
    _gizmoStart = position;
    _ringStartRotation = _studio.activeTransform.rotationDegrees;
    _beginRotationGuide(axis, position, scale, angle);
    _ringPreviousAngle = angle;
    _ringTotal = 0;
    _gizmoHighlight.value = axis;
  }

/// The marks of the rotation guide are 15 degrees apart, and a turn within 2
  /// degrees of one is pulled onto it.
  static const double _snapStep = 15 * math.pi / 180;
  static const double _snapWindow = 2 * math.pi / 180;

  /// The turn the object gets: [total] (radians), pulled onto the nearest mark
  /// when it is within 2 degrees of one. Holding Shift turns freely.
  double _snappedTurn(double total) {
    if (HardwareKeyboard.instance.isShiftPressed) return total;
    final nearest = (total / _snapStep).roundToDouble() * _snapStep;
    return (total - nearest).abs() <= _snapWindow ? nearest : total;
  }

  /// An angle brought between -pi and pi.
  double _wrapAngle(double value) {
    var wrapped = value % (2 * math.pi);
    if (wrapped > math.pi) wrapped -= 2 * math.pi;
    if (wrapped < -math.pi) wrapped += 2 * math.pi;
    return wrapped;
  }

  /// Works out, once when a ring drag begins, which angle each point of the ring
  /// has, so the marks can be put on the ring wherever it is seen from.
  void _beginRotationGuide(
    int axis,
    (double, double, double) position,
    double scale,
    double startAngle,
  ) {
    _ringStartAngle = startAngle;
    final centre = _viewport.screenPoint(position);
    _ringCentre = centre ?? Offset.zero;
    final table = <(double, Offset)>[];
    if (centre != null) {
      for (final ring in _viewport.gizmoRings(
        position,
        kGizmoRingRadius / scale,
      )) {
        if (ring.index != axis) continue;
        for (final point in ring.points) {
          final angle = _viewport.ringAngle(position, axis, point.dx, point.dy);
          if (angle != null) table.add((angle, point));
        }
      }
    }
    _ringTable = table;
    _rotationGuide.value = null;
  }

  /// The place on the ring (render pixels) where the cursor's angle is [theta],
  /// or null when the ring cannot be read there.
  Offset? _ringPointAt(double theta) {
    for (var i = 0; i + 1 < _ringTable.length; i++) {
      final (a, p) = _ringTable[i];
      final (b, q) = _ringTable[i + 1];
      final span = _wrapAngle(b - a);
      if (span.abs() < 1e-6 || span.abs() > 0.6) continue;
      final into = _wrapAngle(theta - a);
      if (into * span < 0 || into.abs() > span.abs()) continue;
      return Offset.lerp(p, q, into / span);
    }
    return null;
  }

  /// Draws the guide for a turn of [turn] radians about [axis].
  void _showRotationGuide(int axis, double turn, bool snapped) {
    if (_ringTable.length < 8) {
      _rotationGuide.value = null;
      return;
    }
    final ticks = <RotationTick>[];
    for (var k = 0; k < 24; k++) {
      final point = _ringPointAt(_ringStartAngle + k * _snapStep);
      if (point == null) continue;
      final length = k % 6 == 0 ? 0.28 : (k % 3 == 0 ? 0.18 : 0.09);
      ticks.add(RotationTick(point, length));
    }
    _rotationGuide.value = RotationGuide(
      axis: axis,
      centre: _ringCentre,
      start: _ringPointAt(_ringStartAngle),
      current: _ringPointAt(_ringStartAngle + turn),
      ticks: ticks,
      degrees: turn * 180 / math.pi,
      snapped: snapped,
    );
  }

  /// How far to shift a move along [axis] (scene units) so it lands on a mark, and
  /// draws the measuring guide for it. [along] is how far the cursor has taken the
  /// object from where the drag began. Holding Shift moves freely.
  double _measureShift(int axis, double along) {
    final (dx, dy, dz) = ViewportController.gizmoAxisDirections[axis];
    final (sx, sy, sz) = _gizmoStart;
    final guides = _viewport.moveGuides(
      axis,
      (sx + dx * along, sy + dy * along, sz + dz * along),
      10 / _panScale,
      snap: !HardwareKeyboard.instance.isShiftPressed,
    );
    final lines = <MeasureLine>[];
    for (final line in guides.lines) {
      final from = _viewport.screenPoint(line.from);
      final to = _viewport.screenPoint(line.to);
      if (from == null || to == null) continue;
      final (ax, ay, az) = line.from;
      final (bx, by, bz) = line.to;
      final length = math.sqrt(
        (bx - ax) * (bx - ax) + (by - ay) * (by - ay) + (bz - az) * (bz - az),
      );
      lines.add(MeasureLine(from, to, line.kind, length));
    }
    _measureLines.value = lines;
    return guides.shift;
  }

  /// Turns the active object about the dragged ring's scene axis by how far
  /// the cursor has gone around it since the drag began.
  void _updateRingDrag(int axis, double x, double y) {
    final angle = _viewport.ringAngle(_gizmoStart, axis, x, y);
    // A ring seen edge-on has no angle: hold the rotation until it can be
    // read again.
    if (angle == null) return;
    // Adding up the small steps lets the turn go past half a circle.
    _ringTotal += _viewport.angleDifference(_ringPreviousAngle, angle);
    _ringPreviousAngle = angle;
    final applied = _snappedTurn(_ringTotal);
    _showRotationGuide(axis, applied, applied != _ringTotal);
    _studio.setActiveRotation(
      _viewport.rotatedEuler(_ringStartRotation, axis, applied),
    );
  }

  void _beginScaleDrag(Offset pointer, double scale) {
    if (_studio.activeLocked) return;
    final position = _studio.activeTransform.position;
    final axes = _studio.activeLocalAxes;
    final handle = _viewport.scaleHandleAt(
      pointer,
      position,
      scale,
      kGizmoLength,
      axes,
    );
    if (handle == null) return;
    final x = pointer.dx / scale;
    final y = pointer.dy / scale;
    if (handle == ViewportController.uniformScaleHandle) {
      final origin = _viewport.screenPoint(position);
      if (origin == null) return;
    _scaleOrigin = Offset(x, y);
    } else {
      final param = _viewport.axisParam(
        position,
        handle,
        x,
        y,
        directions: axes,
      );
      // Grabbed too close to the object's origin to tell how far it was.
      if (param == null || param.abs() < 1e-3) return;
      _gizmoStartParam = param;
    }
    _gizmoAxis = handle;
    _gizmoStart = position;
    _scaleStart = _studio.activeTransform.scale;
    _scaleAxes = axes;
    _scaleRatio = scale;
    _gizmoHighlight.value = handle;
  }

  /// Scales the active object by how far the cursor has moved. On an arrow
  /// the scale on that axis grows and shrinks in proportion to the
  /// cursor's distance along it from the object's origin. On the centre
  /// box all three axes scale together.
  void _updateScaleDrag(int handle, double x, double y) {
    final (sx, sy, sz) = _scaleStart;
    if (handle == ViewportController.uniformScaleHandle) {
      final dragged = (x - _scaleOrigin.dx) * _scaleRatio;
    // Every 100 panel pixels to the right doubles the size and every 100 to
    // the left halves it, so it shrinks as easily as it grows.
      final factor = math.max(
        0.01,
      math.pow(2, dragged / 100).toDouble(),
      );
      _studio.setActiveScale((sx * factor, sy * factor, sz * factor));
      return;
    }
    final param = _viewport.axisParam(
      _gizmoStart,
      handle,
      x,
      y,
      directions: _scaleAxes,
    );
    if (param == null) return;
    final factor = math.max(0.01, param / _gizmoStartParam);
    _studio.setActiveScale((
      handle == 0 ? sx * factor : sx,
      handle == 1 ? sy * factor : sy,
      handle == 2 ? sz * factor : sz,
    ));
  }

  /// Moves the active object along the dragged arrow so the point that was
  /// grabbed stays under the cursor.
  void _updateGizmoDrag(double x, double y) {
    final axis = _gizmoAxis;
    if (axis == null) return;
    if (_studio.tool == StudioTool.rotateObject) {
      _updateRingDrag(axis, x, y);
      return;
    }
    if (_studio.tool == StudioTool.scaleObject) {
      _updateScaleDrag(axis, x, y);
      return;
    }
    final param = _viewport.axisParam(_gizmoStart, axis, x, y);
    if (param == null) return;
    final (dx, dy, dz) = ViewportController.gizmoAxisDirections[axis];
    final raw = param - _gizmoStartParam;
    final along = raw + _measureShift(axis, raw);
    final (sx, sy, sz) = _gizmoStart;
    _studio.setActivePosition((
      sx + dx * along,
      sy + dy * along,
      sz + dz * along,
    ));
  }

void _endDrag() {
    _surfaceDrag = false;
    _editedJoint = null;
    _measureLines.value = const [];
    _viewport.endMoveGuides();
    _dialDrag = false;
    _dialBone = null;
    _rotationGuide.value = null;
    _dialLit.value = 0;
    if (_studio.grabbing) _studio.confirmGrab();
    _draggedJoint = null;
    _gizmoAxis = null;
    _gizmoHighlight.value = null;
  }


/// Whether the pointer is on the ring of the roll dial: within [kRollDialGrab]
  /// panel pixels of it.
  bool _onDial(Offset pointer, double scale) {
    final ring = _studio.rollDialRing(kRollDialRadius / scale);
    if (ring == null || ring.length < 2) return false;
    var nearest = double.infinity;
    for (var i = 0; i + 1 < ring.length; i++) {
      final a = Offset(ring[i].$1 * scale, ring[i].$2 * scale);
      final b = Offset(ring[i + 1].$1 * scale, ring[i + 1].$2 * scale);
      nearest = math.min(nearest, _distanceToSegment(pointer, a, b));
    }
    return nearest <= kRollDialGrab;
  }

  /// How far [point] is from the segment between [a] and [b].
  double _distanceToSegment(Offset point, Offset a, Offset b) {
    final along = b - a;
    final lengthSquared = along.dx * along.dx + along.dy * along.dy;
    if (lengthSquared < 1e-9) return (point - a).distance;
    final from = point - a;
    final t = ((from.dx * along.dx + from.dy * along.dy) / lengthSquared)
        .clamp(0.0, 1.0)
        .toDouble();
    return (point - (a + along * t)).distance;
  }

  /// Starts turning the roll dial if the pointer is on its ring and the ring can
  /// be read (seen edge-on it cannot). Any other drag goes on as before.
  void _beginDialDrag(Offset pointer, double scale) {
    if (!_onDial(pointer, scale)) return;
    final bone = _studio.selectedBone;
    final angle = _studio.rollDialAngle(pointer.dx / scale, pointer.dy / scale);
    if (bone == null || angle == null) return;
    _dialDrag = true;
    _dialBone = bone;
    _dialPrevious = angle;
    _dialTotal = 0;
    _dialStartRoll = _studio.boneRoll(bone);
    _dialLit.value = 2;
  }

  /// Rolls the joint by how far the cursor has gone around the dial since the
  /// drag began.
  void _updateDialDrag(double x, double y) {
    final bone = _dialBone;
    final angle = _studio.rollDialAngle(x, y);
    // A ring seen edge-on has no angle: hold the roll until it can be read again.
    if (bone == null || angle == null) return;
    // Adding up the small steps lets the turn go past half a circle.
    var step = angle - _dialPrevious;
    while (step > math.pi) {
      step -= 2 * math.pi;
    }
    while (step < -math.pi) {
      step += 2 * math.pi;
    }
    _dialTotal += step;
    _dialPrevious = angle;
    var degrees = _dialStartRoll + _dialTotal * 180 / math.pi;
    // Held between -180 and 180, as the Roll slider shows it.
    degrees = ((degrees + 180) % 360 + 360) % 360 - 180;
    _studio.rollBone(bone, degrees);
  }

  /// Lights up the gizmo arrow under the cursor while nothing is dragged.
void _updateHover(Offset pointer, double scale) {
    // The roll dial lights up while the cursor is on its ring.
    final dialLit = _onDial(pointer, scale) ? 1 : 0;
    if (_dialLit.value != dialLit) _dialLit.value = dialLit;
    if (_gizmoAxis != null) return;
    final position = _studio.activeTransform.position;
    switch (_studio.tool) {
      case StudioTool.moveObject:
        _gizmoHighlight.value = _viewport.gizmoAxisAt(
          pointer,
          position,
          scale,
          kGizmoLength,
        );
      case StudioTool.rotateObject:
        _gizmoHighlight.value = _viewport.gizmoRingAt(
          pointer,
          position,
          scale,
          kGizmoRingRadius,
        );
      case StudioTool.scaleObject:
        _gizmoHighlight.value = _viewport.scaleHandleAt(
          pointer,
          position,
          scale,
          kGizmoLength,
          _studio.activeLocalAxes,
        );
      case StudioTool.select:
      case StudioTool.placeBones:
      case StudioTool.move:
        _gizmoHighlight.value = null;
    }
  }

  Widget _buildRender(BuildContext context, int textureId) {
    return LayoutBuilder(
      builder: (context, constraints) {
        _requestSize(
          constraints.biggest,
          MediaQuery.devicePixelRatioOf(context),
        );
        // From render pixels (what the engine reports) to panel pixels.
        final scale = constraints.maxWidth / _renderSize.width;
        final render = Listener(
          onPointerSignal: _handlePointerSignal,
          onPointerHover: (event) {
            _brushCursor.value = event.localPosition;
            _updateHover(event.localPosition, scale);
            if (_studio.grabbing) {
              _studio.grabTo(
                event.localPosition.dx / scale,
                event.localPosition.dy / scale,
              );
            }
          },
          onPointerDown: (event) {
            if (_studio.grabbing && event.buttons == kSecondaryMouseButton) {
              _studio.cancelGrab();
              return;
            }
            _paintDown(event, scale);
          },
          onPointerMove: (event) {
            _paintMove(event, scale);
            _handleMiddleDrag(event, scale);
          },
          onPointerUp: (_) => _paintUp(),
          onPointerCancel: (_) => _paintUp(),
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTapUp: (details) => _handleTap(details, scale),
            onPanStart: (details) => _handlePanStart(details, scale),
            onPanUpdate: (details) => _handlePanUpdate(details, scale),
            onPanEnd: (_) => _endDrag(),
            onPanCancel: _endDrag,
            child: Stack(
              fit: StackFit.expand,
              children: [
                Texture(textureId: textureId),
                IgnorePointer(
                  child: CustomPaint(
                    painter: MeasureGuidePainter(
                      lines: _measureLines,
                      renderWidth: _renderSize.width,
                    ),
                  ),
                ),
                IgnorePointer(
                  child: CustomPaint(
                    painter: RotationGuidePainter(
                      guide: _rotationGuide,
                      renderWidth: _renderSize.width,
                    ),
                  ),
                ),
                IgnorePointer(
                  child: CustomPaint(
                    painter: RollDialPainter(
                      studio: _studio,
                      renderWidth: _renderSize.width,
                      lit: _dialLit,
                      repaint: Listenable.merge([
                        _overlayTick,
                        _studio,
                        _dialLit,
                      ]),
                    ),
                  ),
                ),
                IgnorePointer(
                  child: CustomPaint(
                    painter: BrushCursorPainter(
                      studio: _studio,
                      cursor: _brushCursor,
                    ),
                  ),
                ),
                IgnorePointer(
                  child: CustomPaint(
                    painter: FrameOverlayPainter(
                      viewport: _viewport,
                      renderWidth: _renderSize.width,
                      repaint: _overlayTick,
                    ),
                  ),
                ),
                IgnorePointer(
                  child: CustomPaint(
                    painter: SkeletonOverlayPainter(
                      viewport: _viewport,
                      studio: _studio,
                      renderWidth: _renderSize.width,
                      repaint: Listenable.merge([_overlayTick, _studio]),
                    ),
                  ),
                ),
                IgnorePointer(
                  child: CustomPaint(
                    painter: GizmoOverlayPainter(
                      viewport: _viewport,
                      studio: _studio,
                      renderWidth: _renderSize.width,
                      highlighted: _gizmoHighlight,
                      repaint: Listenable.merge([
                        _overlayTick,
                        _studio,
                        _gizmoHighlight,
                      ]),
                    ),
                  ),
                ),
              ],
            ),
          ),
        );
        return DragTarget<String>(
          onAcceptWithDetails: (details) {
            // The tray uses the pointer anchor strategy, so the drop offset
            // is the pointer's global position. Make it local to the render
            // area, then convert panel pixels to render pixels.
            final box = context.findRenderObject() as RenderBox;
            final local = box.globalToLocal(details.offset);
            showMessage(
              context,
              _studio.addShape(
                details.data,
                local.dx / scale,
                local.dy / scale,
              ),
            );
          },
          builder: (context, candidate, rejected) => render,
        );
      },
    );
  }

  /// What the viewport shows when the graphics could not be started: the
  /// reason, in plain words. Menus, panels and saving still work.
  Widget _graphicsErrorView(String message) {
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 460),
        child: Padding(
          padding: const EdgeInsets.all(24),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              const Icon(
                Icons.warning_amber_rounded,
                color: HuskColors.orange,
                size: 36,
              ),
              const SizedBox(height: 12),
              const Text(
                'The viewport could not start',
                style: TextStyle(fontSize: 16, fontWeight: FontWeight.w700),
              ),
              const SizedBox(height: 8),
              Text(
                message,
                textAlign: TextAlign.center,
                style: const TextStyle(
                  color: HuskColors.textSecondary,
                  fontSize: 13,
                ),
              ),
              const SizedBox(height: 8),
              const Text(
                'The rest of Husk still works. Restart Husk after updating '
                'your graphics driver.',
                textAlign: TextAlign.center,
                style: TextStyle(
                  color: HuskColors.textSecondary,
                  fontSize: 13,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final textureId = _textureId;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [

      ViewportToolStrip(actions: widget.actions),
        WeightBrushBar(actions: widget.actions),        Expanded(
          child: Container(
            color: HuskColors.canvas,
            child: _graphicsError != null
                ? _graphicsErrorView(_graphicsError!)
                : textureId == null
                ? const Center(
                    child: CircularProgressIndicator(color: HuskColors.orange),
                  )
                : Stack(
                    fit: StackFit.expand,
                    children: [
                      _buildRender(context, textureId),
                      if (!_studio.viewportMaximized)
                        Positioned(
                          left: 0,
                          right: 0,
                          bottom: 12,
                          child: Center(
                            child: SizedBox(
                              width: 1000,
                              child: ClipRRect(
                                borderRadius: BorderRadius.circular(8),
                                child: ShapesTray(studio: _studio),
                              ),
                            ),
                          ),
                        ),
                      if (!_studio.viewportMaximized && !_studio.toolsCollapsed)
                        Positioned(
                          left: 12,
                          top: 12,
                          child: ToolColumn(studio: _studio, floating: true),
                        ),
                      Positioned(
                        left: 14,
                        bottom: 14,
                        child: FirstTimeHint(
                          studio: _studio,
                          id: 'edit_grab',
                          visibleWhen: (studio) => studio.grabbing,
                          title: 'Moving a joint',
                          lines: const [
                            'The joint follows the mouse. Click to put it down.',
                            'Esc or a right click cancels, and a bone made with E goes away.',
                          ],
                        ),
                      ),
                      Positioned(
                        right: 14,
                        top: 14,
                        child: FirstTimeHint(
                          studio: _studio,
                          id: 'edit_mode',
                          visibleWhen: (studio) => studio.mode == 'edit',
                          title: 'Edit Mode',
                          lines: const [
                            'Click a joint dot to select it. Drag it to move it: the bones below it stay where they are.',
                            'The Place bones tool drops a new bone where you click, below the selected joint. With nothing selected it starts a new root.',
                            'Delete removes the selected bone: the bones below it join its parent. Ctrl+Z undoes.',
                            'Edit Mode shows the rest pose. Tab goes back to Object Mode.',
                          ],
                        ),
                      ),
                      Positioned(
                        right: 14,
                        top: 14,
                        child: FirstTimeHint(
                          studio: _studio,
                          id: 'weight_paint',
                          visibleWhen: (studio) => studio.mode == 'weight_paint',
                          title: 'Weight Paint',
                          lines: const [
                            'Colours show how much the selected joint moves each part of the mesh: red is fully, blue is not at all.',
                            'Drag on the mesh to paint that joint\'s weight. Ctrl + drag takes it away, Shift + drag smooths it.',
                            'Click a joint dot to pick another joint. Middle drag orbits.',
                            'Weight, Strength, Radius and the blend modes are in the bar above. [ and ] resize the brush.',
                          ],
                        ),
                      ),
                      if (_studio.viewportMaximized)
                        Positioned(
                          left: 12,
                          top: 12,
                          child: ToolColumn(studio: _studio, floating: true),
                        ),
                      if (_studio.viewportMaximized)
                        Positioned(
                          left: 0,
                          right: 0,
                          bottom: 12,
                          child: Center(
                            child: MaximizedBar(actions: widget.actions),
                          ),
                        ),
                    ],
                  ),
          ),
        ),
      ],
    );
  }
}
