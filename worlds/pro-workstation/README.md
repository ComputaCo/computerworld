# Professional workstation

One offline Ubuntu workstation (an intranet wiki is its only service) with the professional applications installed: FreeCAD,
KiCad, DB Browser for SQLite, LibreOffice Writer and Calc, GIMP, Pinta, Kdenlive and the
Video Editor, Rhythmbox, Maps, Thunderbird Mail and Visual Studio Code. It is
[agent-desktop](../agent-desktop) with a fuller application list. It exists for
[expert procedures](../../docs/expert-procedures.md): engineering, analysis and media
work performed through the GUI, seeded and verified. Those procedures, 18 of them
(CAD, EDA, media and office), are in [`procedures/`](procedures/).

    cargo run -p cw-blueprint --bin cw-world -- build worlds/pro-workstation/world.yml

`world.json` is generated from `world.yml` and `computers/workstation/`; edit those.
