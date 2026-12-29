# MarkDown Lite

A small Markdown reader for Windows x64 with a basic editor and a Simplified Chinese interface.

[Download](https://github.com/pieyixi/MarkDown-Lite/releases/latest) and run `MarkDown.exe`. Press `Ctrl+O` to open a file or `Ctrl+E` to switch between reading and editing.

To build on Windows, install Rust with rustup and MinGW-w64, then run `cargo build --release --locked`.

On a Linux host with stable Rust, run the portable core tests with
`cargo +stable test --locked --target x86_64-unknown-linux-gnu`.
For a Windows x64 cross-build, install MinGW-w64 and the Rust
`x86_64-pc-windows-gnu` target, then run
`WINDRES=x86_64-w64-mingw32-windres cargo +stable build --release --locked`.
Run the complete suite with `cargo test --locked` on Windows.

In reading mode, click a heading link such as `#getting-started` or a relative link
such as `guide.md#安装`. Drag across a link to select text. Use Alt+Left to go
back within a document. Web links offer to copy the address for offline use.

In the editor, Ctrl+B and Ctrl+I toggle Markdown bold and italic markers around
the selection. Ctrl+K inserts a link and places the caret in the missing field.
Ctrl+Z undoes one shortcut operation. At a list item's end, Enter continues
the list or exits an empty item. Shift+Enter keeps the native line break.

Ctrl+F starts with a short, single-line selection in reading or editing mode.
Ctrl+H opens replacement in the Markdown source. Replace All is one undo step.

After a release build on an interactive Windows desktop, run
`cargo test --locked release_window_round_trip -- --ignored` to launch an
isolated executable copy, verify first paint, switch to the editor, save a
UTF-8 BOM/CRLF document and return to reading. Set `MARKDOWN_SMOKE_EXE`
to override the default release path. File association updates are disabled
for this test.

Ctrl+Shift+T reopens a recently closed file in its previous tab position.
The history keeps up to 16 paths in memory for this session. It never restores
discarded edits or untitled documents.
