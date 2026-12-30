# Does the hanging office light show a cover between its ribs?

Priority: P3
Needs: Tale of Two Wastelands (or Fallout 3) at `GermPoliceHQ01`, unattended, screenshots
Spec: #3035

**What NVForever does now** [observed: `fnvtool nif decode`, the picture at the report's place]:
the light over (1640, 280, 6944) (`offrmlight02b.nif`, reference 0x9E702 of Fallout3.esm)
shows its frame, its ribs and dark tubes. The model has four shapes, all opaque, none of them
a cover over the ribs. Two have a glow colour of their own that flickers for 2.3 s and ends
at black (controller flags 76: played once and held), so the light goes dark for good soon
after the cell loads.

**Steps**: `coc GermPoliceHQ01`, stand at (1722, 283, 6721), heading 300, looking up 45 degrees.
Screenshots at 1 s, 5 s and 20 s, with the Pip-Boy light off and on.

**Report**: whether anything closes the space between the ribs, and whether the tubes stay
dark, stay lit or go on flickering.
