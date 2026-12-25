import 'package:flutter/material.dart';
import 'package:husk_app/ui/husk_theme.dart';

/// The shortcuts manual: every key and mouse action in Husk in one place,
/// shown by Help > Keyboard Shortcuts (Ctrl+/), one table per group.
///
/// KEEP THIS FILE CURRENT. Whenever a shortcut is added, changed or removed
/// anywhere in the app, change its line here in the same edit.
///
/// Not audited yet: keys inside the timeline, the tool column and the side
/// panels. The tool names below are the ones the code uses; check them
/// against the labels in the tool column.

/// One line of the manual: the keys or mouse action, and what it does.
class ShortcutEntry {
  const ShortcutEntry(this.keys, this.does);

  final String keys;
  final String does;
}

/// A titled group of lines in the manual.
class ShortcutSection {
  const ShortcutSection(this.title, this.entries);

  final String title;
  final List<ShortcutEntry> entries;
}

/// THE MANUAL. Add new shortcuts here.
const List<ShortcutSection> shortcutSections = [
  ShortcutSection('File', [
    ShortcutEntry('Ctrl+S', 'Save the project (asks where the first time)'),
    ShortcutEntry('Ctrl+Shift+S', 'Save the project under a new name'),
    ShortcutEntry('Ctrl+O', 'Open a project'),
  ]),
  ShortcutSection('Edit', [
    ShortcutEntry('Ctrl+Z', 'Undo the last change to the scene'),
    ShortcutEntry('Ctrl+Shift+Z', 'Redo what you undid'),
    ShortcutEntry('Delete', 'Delete the active object'),
    ShortcutEntry('Shift+D', 'Duplicate the active object beside itself'),
    ShortcutEntry('Ctrl+C', 'Copy the active object'),
    ShortcutEntry('Ctrl+V', 'Paste the copied object'),
    ShortcutEntry(
      'F2',
      'Rename the active item: the selected bone in Edit, Pose or Weight Paint Mode (also Edit > Rename active item...)',
    ),
  ]),
  ShortcutSection('Move around the view', [
    ShortcutEntry('Middle drag', 'Orbit the view'),
    ShortcutEntry('Shift + middle drag', 'Pan the view'),
    ShortcutEntry('Mouse wheel', 'Zoom in and out'),
    ShortcutEntry('- or Numpad -', 'Zoom out'),
    ShortcutEntry('= or Numpad +', 'Zoom in'),
    ShortcutEntry(
      'Home',
      'Frame All: fit every object in the view (also in the View menu)',
    ),
    ShortcutEntry(
      '. or Numpad .',
      'Frame Selected: fit the active object in the view (also in the View menu)',
    ),
  ]),
  ShortcutSection('Standard views', [
    ShortcutEntry('1', 'Front view'),
    ShortcutEntry('Ctrl+1', 'Back view'),
    ShortcutEntry('3', 'Right view'),
    ShortcutEntry('Ctrl+3', 'Left view'),
    ShortcutEntry('7', 'Top view'),
    ShortcutEntry('Ctrl+7', 'Bottom view'),
    ShortcutEntry('5', 'Switch between perspective and orthographic'),
    ShortcutEntry(
      'Numpad 1, 3, 5, 7',
      'Work like the number keys, with Ctrl for the opposite side',
    ),
  ]),
  ShortcutSection('Window', [
    ShortcutEntry(
      'Ctrl+Space',
      'Maximize the viewport, or bring the panels back',
    ),
    ShortcutEntry('Ctrl+/', 'Open this manual'),
    ShortcutEntry('T', 'Hide or show the tool strip on the left'),
    ShortcutEntry('N', 'Hide or show the side panel on the right'),
  ]),
    ShortcutSection('Tools (Object Mode)', [
    ShortcutEntry('G', 'Switch to the Move object tool'),
    ShortcutEntry('R', 'Switch to the Rotate object tool'),
    ShortcutEntry('S', 'Switch to the Scale object tool'),
  ]),
  ShortcutSection('Modes', [
    ShortcutEntry(
      'Tab',
      'Switch between Object Mode and Edit Mode (a rig, or a shape that can hold bones)',
    ),
    ShortcutEntry(
      'Ctrl+Tab',
      'Switch between Object Mode and Pose Mode (a rig, or a mesh that has bones)',
    ),
    ShortcutEntry(
      'Mode menu (viewport header)',
            'Pick Object Mode, Edit Mode, Pose Mode, Weight Paint or Texture Paint, whichever the active object allows',
    ),
  ]),
  ShortcutSection('Edit Mode', [
    ShortcutEntry('Click a joint dot', 'Select that joint'),
    ShortcutEntry(
      'E',
      'Grow a new bone out of the selected joint and move it with the mouse. Click to put it down',
    ),
    ShortcutEntry(
      'G',
      'Move the selected joint with the mouse. Click to put it down',
    ),
    ShortcutEntry(
      'Esc or right click (while moving a joint)',
      'Cancel the move, and a bone just made with E goes away',
    ),
    ShortcutEntry(
      'Mirror button (header), or Edit > Mirror selected bones',
      'Copy the selected joint and everything below it to the other side of the centre. Left becomes right',
    ),
    ShortcutEntry(
      'X Mirror switch (header), or Edit > X-Axis Mirror',
      'While on, moving a joint (drag or G) also moves the joint with the flipped name (arm.L and arm.R) to the other side',
    ),
    ShortcutEntry(
      'Drag a joint dot (Select tool)',
      'Move that joint. The bones below it stay where they are',
    ),
    ShortcutEntry('Click (Place bones tool)', 'Place a bone below the selected joint'),
    ShortcutEntry(
      'Edit > Fit human to model..., then 5 clicks',
      'Fit the default human skeleton to the active model, which must have no bones: click the chin, the groin, then the wrist, the elbow and the knee on one side. Esc cancels',
    ),
    ShortcutEntry(
      'Edit > Fit face to head..., then 3 clicks',
      'Give the active model, which must have no bones, a head joint, a jaw and both eyes: click the chin, an eye, then the jaw hinge in front of the ear. Esc cancels',
    ),
    ShortcutEntry(
      'Delete',
      'Delete the selected bone. The bones below it join its parent',
    ),
  ]),
  ShortcutSection('Weight Paint', [
    ShortcutEntry(
      'Drag',
      'Paint the weights of the selected joint under the brush circle',
    ),
    ShortcutEntry('Ctrl + drag', 'Take weight away instead (Subtract)'),
    ShortcutEntry(
      'Shift + drag',
      'Smooth the weights toward their neighbours instead of painting (the Smooth button does the same)',
    ),
    ShortcutEntry('Click a joint dot', 'Choose which joint to paint'),
    ShortcutEntry('[ and ]', 'Make the brush smaller or bigger'),
    ShortcutEntry(
      'Middle drag',
      'Orbit the view (Shift + middle drag pans)',
    ),
  ]),
    ShortcutSection('Texture Paint', [
    ShortcutEntry('Drag', 'Paint colour on the active object under the brush circle'),
    ShortcutEntry('Ctrl + drag', 'Erase on the chosen layer'),
    ShortcutEntry('[ and ]', 'Make the brush smaller or bigger'),
    ShortcutEntry('Ctrl+Z', 'Take back the last whole stroke'),
    ShortcutEntry('Middle drag', 'Orbit the view (Shift + middle drag pans)'),
  ]),
  ShortcutSection('Animation', [
    ShortcutEntry('Space', 'Play or pause the animation'),
  ]),
  ShortcutSection('In the viewport', [
    ShortcutEntry(
      'Click a joint dot',
      'Select that joint (Pose Mode, Weight Paint, or with the Place bones tool)',
    ),
    ShortcutEntry(
      'Click an object',
      'Make it the active object (Select, Move object, Rotate object and '
          'Scale object tools)',
    ),
    ShortcutEntry('Click (Place bones tool)', 'Place a bone'),
    ShortcutEntry(
      'Drag a joint (Select tool, Pose Mode)',
      'Pose it: swings its parent, or bends the limb above it when IK is '
          'on. Dragging a root joint moves the whole character',
    ),
    ShortcutEntry('Drag (Move tool, Pose Mode)', 'Move the whole character'),
    ShortcutEntry(
      'Drag the ring round the selected joint (Select tool, Pose Mode)',
      'Roll that joint about its own bone: for the wrist, the hand turns and the forearm twists with it. A drag that starts anywhere else poses or orbits as usual',
    ),
    ShortcutEntry(
      'Drag an arrow (Move object tool)',
      'Move the object along that axis. A guide shows the gap in cm to the nearest thing on each side and to the ground, goes green with an equals sign when the gap matches another gap in the scene, and the move snaps to touching, to a matching gap, or to lining up with another object when it is within 10 pixels. Hold Shift to move freely',
    ),
    ShortcutEntry(
      'Drag a ring (Rotate object tool)',
      'Turn the object about that axis. A guide shows the angle, with marks every 15 degrees (longer at 45 and 90), and the turn snaps to a mark when it is within 2 degrees. Hold Shift to turn freely',
    ),
    ShortcutEntry(
      'Drag a handle (Scale object tool)',
      'Scale along an arrow, or use the centre box to scale all three axes',
    ),
    ShortcutEntry(
      'Drag on empty space',
      'Orbit the view (Select, Place bones and the object tools)',
    ),
    ShortcutEntry(
      'Drop a shape from the tray',
      'Add that shape to the scene where you drop it',
    ),
  ]),
];

/// The manual as a dialog: one table per group, so every group stands apart.
class ShortcutsDialog extends StatelessWidget {
  const ShortcutsDialog({super.key});

  @override
  Widget build(BuildContext context) {
    return Dialog(
      backgroundColor: HuskColors.panel,
      insetPadding: const EdgeInsets.all(24),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 1000, maxHeight: 860),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(28, 18, 12, 12),
              child: Row(
                children: [
                  const Expanded(
                    child: Text(
                      'Keyboard shortcuts',
                      style: TextStyle(
                        fontSize: 22,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ),
                  IconButton(
                    tooltip: 'Close',
                    onPressed: () => Navigator.of(context).pop(),
                    icon: const Icon(Icons.close),
                  ),
                ],
              ),
            ),
            const Divider(height: 1, color: HuskColors.border),
            Flexible(
              child: SingleChildScrollView(
                padding: const EdgeInsets.fromLTRB(28, 4, 28, 28),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    for (final section in shortcutSections)
                      _SectionTable(section),
                  ],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// One group of the manual: its title, then a bordered table with a header
/// row and a ruled row for every shortcut.
class _SectionTable extends StatelessWidget {
  const _SectionTable(this.section);

  final ShortcutSection section;

  TableRow _headerRow() {
    const style = TextStyle(
      color: HuskColors.textSecondary,
      fontSize: 12,
      fontWeight: FontWeight.w600,
      letterSpacing: 0.8,
    );
    return TableRow(
      decoration: BoxDecoration(color: HuskColors.canvas),
      children: const [
        _Cell(child: Text('SHORTCUT', style: style)),
        _Cell(child: Text('WHAT IT DOES', style: style)),
      ],
    );
  }

  TableRow _entryRow(ShortcutEntry entry) {
    return TableRow(
      children: [
        _Cell(
          child: Align(
            alignment: Alignment.centerLeft,
            child: _KeyChip(entry.keys),
          ),
        ),
        _Cell(
          child: Text(
            entry.does,
            style: const TextStyle(
              color: HuskColors.textSecondary,
              fontSize: 14,
              height: 1.35,
            ),
          ),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(top: 22),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            section.title.toUpperCase(),
            style: const TextStyle(
              color: HuskColors.orange,
              fontSize: 13,
              fontWeight: FontWeight.w700,
              letterSpacing: 1.6,
            ),
          ),
          const SizedBox(height: 10),
          Container(
            clipBehavior: Clip.antiAlias,
            decoration: BoxDecoration(
              border: Border.all(color: HuskColors.border),
              borderRadius: BorderRadius.circular(8),
            ),
            child: Table(
              columnWidths: const {
                0: FixedColumnWidth(300),
                1: FlexColumnWidth(),
              },
              defaultVerticalAlignment: TableCellVerticalAlignment.middle,
              border: const TableBorder(
                horizontalInside: BorderSide(color: HuskColors.border),
                verticalInside: BorderSide(color: HuskColors.border),
              ),
              children: [
                _headerRow(),
                for (final entry in section.entries) _entryRow(entry),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _Cell extends StatelessWidget {
  const _Cell({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      child: child,
    );
  }
}

class _KeyChip extends StatelessWidget {
  const _KeyChip(this.label);

  final String label;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
      decoration: BoxDecoration(
        border: Border.all(color: HuskColors.border),
        borderRadius: BorderRadius.circular(5),
      ),
      child: Text(label, style: HuskText.readout.copyWith(fontSize: 13)),
    );
  }
}