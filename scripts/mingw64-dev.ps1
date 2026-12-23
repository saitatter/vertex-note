param(
    [ValidateSet("configure", "build", "test", "vertex-tests", "run", "all",
                 "configure-qt", "build-qt", "run-qt", "all-qt")]
    [string] $Task = "all"
)

$ErrorActionPreference = "Stop"

$bash = "C:\msys64\usr\bin\bash.exe"
if (-not (Test-Path -LiteralPath $bash)) {
    throw "MSYS2 was not found at $bash. Install MSYS2 first, then run this script again."
}

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$escapedRepoRoot = $repoRoot.Replace("'", "'\''")
$repoUnix = (& $bash -lc "cygpath -u '$escapedRepoRoot'").Trim()

function Invoke-Ucrt64 {
    param([Parameter(Mandatory = $true)][string] $Command)

    $prefix = "export MSYSTEM=UCRT64; export PATH=/ucrt64/bin:/usr/bin:`$PATH; export XDG_DATA_DIRS=/ucrt64/share:/usr/local/share:/usr/share; cd '$repoUnix'"
    & $bash -lc "$prefix && $Command"
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
}

function Configure-VertexNoteQt {
    Invoke-Ucrt64 "cmake -S . -B build/ucrt64-qt -G Ninja -DENABLE_GTEST=ON -DDOWNLOAD_GTEST=ON -DENABLE_QT_SHELL=ON -DCMAKE_PREFIX_PATH=/ucrt64"
}

function Build-VertexNoteQt {
    Invoke-Ucrt64 "cmake --build build/ucrt64-qt --target vertexnote-qt-shell"
}

function Build-TestsQt {
    Invoke-Ucrt64 "cmake --build build/ucrt64-qt --target test-units"
}

switch ($Task) {
    "configure" {
        Configure-VertexNoteQt
    }
    "build" {
        Configure-VertexNoteQt
        Build-VertexNoteQt
    }
    "configure-qt" {
        Configure-VertexNoteQt
    }
    "build-qt" {
        Configure-VertexNoteQt
        Build-VertexNoteQt
    }
    "test" {
        Configure-VertexNoteQt
        Build-TestsQt
        Invoke-Ucrt64 "./build/ucrt64-qt/test/test-units.exe"
    }
    "vertex-tests" {
        Configure-VertexNoteQt
        Build-TestsQt
        Invoke-Ucrt64 "./build/ucrt64-qt/test/test-units.exe --gtest_filter='VertexNote*'"
    }
    "run" {
        Configure-VertexNoteQt
        Build-VertexNoteQt
        Invoke-Ucrt64 "./build/ucrt64-qt/vertex-note-qt-shell.exe"
    }
    "run-qt" {
        Configure-VertexNoteQt
        Build-VertexNoteQt
        Invoke-Ucrt64 "./build/ucrt64-qt/vertex-note-qt-shell.exe"
    }
    "all" {
        Configure-VertexNoteQt
        Build-VertexNoteQt
        Build-TestsQt
        Invoke-Ucrt64 "./build/ucrt64-qt/test/test-units.exe"
    }
    "all-qt" {
        Configure-VertexNoteQt
        Build-VertexNoteQt
        Build-TestsQt
        Invoke-Ucrt64 "./build/ucrt64-qt/test/test-units.exe"
    }
}
