# Packages of the Rust version

| Folder | Result | Needs |
| --- | --- | --- |
| `windows` | Installer and portable archive | NSIS |
| `linux` | Debian package and archive | `dpkg-deb` |
| `macos` | Application in a disk image, only signed ad hoc | Tools of Apple |

Build the program with `cargo build --release --locked -p vertex-app` first, then run the script of the platform. The
results are in `target/packages`. The workflow [rust-packages.yml](../.github/workflows/rust-packages.yml) does the same for pull
requests that change the packaging, installs the results, and keeps them as artifacts.

The packages are called "VertexNote Preview", as they can be installed next to the C++ version. They are not part of
releases yet, and only open files of VertexNote by default if there is no other application for them.
