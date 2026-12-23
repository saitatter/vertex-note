# macOS build

VertexNote needs macOS 13.3 or later. The commands use [Homebrew](https://brew.sh/), like the
checks of pull requests in `.github/actions/install_deps_mac`.

Homebrew no longer provides prebuilt Qt and Poppler packages for Macs with Intel processors. The
same steps apply there, but compile these libraries from source, which takes hours. Pull requests
are only checked on Apple silicon for this reason.

## Dependencies

```sh
xcode-select --install
brew install cmake ninja pkgconf qtbase qtsvg poppler libxml2 libzip lua portaudio libsndfile qpdf zstd gettext
```

## Build and run

```sh
cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=RelWithDebInfo \
  -DENABLE_FLOAT_FROM_CHARS=off -DCMAKE_PREFIX_PATH="$(brew --prefix)" \
  -DCMAKE_INSTALL_PREFIX="$PWD/build/install"
cmake --build build
./build/vertex-note-qt-shell
```

## Tests

Configure with `-DENABLE_GTEST=ON -DDOWNLOAD_GTEST=ON`, then:

```sh
cmake --build build --target test-units
./build/test/test-units
```

## App bundle

`macdeployqt` from `qtbase` copies the libraries into the bundle:

```sh
cmake --install build
./mac-setup/build-app.sh build/install
```

This creates `mac-setup/VertexNote.app`. It is not signed, so macOS asks for confirmation when it is
opened for the first time on another computer.
