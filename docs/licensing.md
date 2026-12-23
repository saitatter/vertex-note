# Licensing

VertexNote as a whole is distributed under the **GNU Affero General Public License, version 3 or later**
([LICENSE](../LICENSE)). Its parts are:

| Part | License |
| --- | --- |
| New Rust code (`crates/vertex-geometry`, `crates/vertex-render`, `crates/vertex-app`) | AGPL-3.0-or-later |
| Rust ports of Xournal++ code (`crates/vertex-xopp`, `crates/vertex-render/src/paper.rs`) | GPL-3.0-or-later |
| C++ code (`src`, `test`) | GPL-2.0-or-later, as stated in the file headers |
| Icons, fonts and bundled libraries | See [copyright.txt](../copyright.txt) |

## Why not everything is AGPL

Most of the C++ code was written by the Xournal++ contributors, who published it under GPL-2.0-or-later. Only
the copyright holders can change the license of their code, so those files keep their headers and notices.

Combining is allowed, though. "Or later" permits using the code under GPLv3, and section 13 of both GPLv3 and
AGPLv3 explicitly permits combining works under these two licenses. The combined program is then subject to the
AGPL, including its rule that users who interact with a modified version over a network must be offered its source.

Releases up to 0.3.1 remain available under the terms they were published with.

## Rules for contributions

- Start new files with `SPDX-License-Identifier: AGPL-3.0-or-later`.
- Code that is translated from Xournal++, rather than written from scratch, is a derived work. Use
  `GPL-3.0-or-later` for it and keep the attribution in `copyright.txt`.
- Never remove existing copyright notices.
- Dependencies must be compatible with AGPLv3. MIT, BSD, ISC, Zlib, MPL-2.0 and Apache-2.0 are; GPL-2.0-*only* is not.
