# caditor platforms

Linux is the primary platform and Windows the only other one; macOS is not a goal. Packaging,
distribution and checks that need a real machine.

Entries are tagged and ordered as `ROADMAP.md` describes.

- [medium · medium] Windows is used by hand on a real desktop, but a model and its journal on a USB
  stick (FAT32/exFAT, no POSIX rename) and on a network share are not yet checked there.
- [low · medium · blocked by: the project's decision to publish no maintainer identity] The MSI
  and `caditor.exe` are not code-signed, so SmartScreen warns on first run; signing needs a
  certificate tied to an identity.
- [low · medium · blocked by: the project's decision to publish no maintainer identity or repository
  URL] The Linux `.deb`, `.rpm` and AppImage never update themselves: AppImage self-update needs
  update information and a `.zsync` file naming the repository the release is published in, and a
  `.deb` or `.rpm` update needs a package repository to add to the package manager, neither of
  which the project publishes (`docs/RELEASING.md`), so caditor is also not in a software centre.
- [low · medium · blocked by: the project's decision to publish no maintainer identity or repository
  URL] No Flatpak or AUR package: both need a maintainer identity and repository URL in their
  metadata, which the project does not publish (`docs/RELEASING.md`); `packaging/arch/PKGBUILD` only
  builds locally.
- [low · medium · blocked by: winit reading and setting a Wayland window's position] The keyboard
  commands that move the window (`Command::Window`) are refused on Wayland, which gives a client no
  position, so moving a window there takes the compositor's own keys; resizing works. Check them by
  hand on X11, Windows, and GNOME and KDE on Wayland.
- [medium · medium] Screen readers and the system contrast and motion settings are tested only
  through the accessibility tree and a pretended setting. On a real Windows machine, check NVDA
  and Narrator against the list in `docs/ACCESSIBILITY.md` (`SPI_GETHIGHCONTRAST` read by
  `caditor_windows::high_contrast`, the start-order of the screen reader and the window), and on
  Linux Orca on GNOME and KDE, including the `contrast` and `reduced-motion` portal settings
  changing while caditor runs.
- [low · medium] A journal beside a model in a folder a sync client carries to other machines
  (OneDrive syncs Documents by default on Windows; Dropbox) is checked only by tests that write
  another computer's header: its header names the machine and boot that wrote it and caditor asks
  before touching another computer's journal (`file-journal.md`). Try it by hand on a real synced
  folder with two machines, including the client's conflict copies of a journal both wrote.
