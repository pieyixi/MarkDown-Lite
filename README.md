# MarkDown Lite

A small Markdown reader for Windows x64 with a basic editor and a Simplified Chinese interface.

[Download](https://github.com/pieyixi/MarkDown-Lite/releases/latest) and run `MarkDown.exe`. Press `Ctrl+O` to open a file or `Ctrl+E` to switch between reading and editing.

To build on Windows, install Rust with rustup and MinGW-w64, then run `cargo build --release --locked`.

On a Linux host with stable Rust, run the portable parser and settings tests with
`cargo +stable test --locked --target x86_64-unknown-linux-gnu`.
For a Windows x64 cross-build, install MinGW-w64 and the Rust
`x86_64-pc-windows-gnu` target, then run
`WINDRES=x86_64-w64-mingw32-windres cargo +stable build --release --locked`.
Run the complete suite with `cargo test --locked` on Windows.

In reading mode, click a heading link such as \`#getting-started\` or a relative link
such as \`guide.md#安装\`. Drag across a link to select text. Use Alt+Left to go
back within a document. Web links offer to copy the address for offline use.

In the editor, Ctrl+B and Ctrl+I toggle Markdown bold and italic markers around
the selection. Ctrl+K inserts a link and places the caret in the missing field.
Ctrl+Z undoes one shortcut operation.

Ctrl+F starts with a short, single-line selection in reading or editing mode.
Ctrl+H opens replacement in the Markdown source. Replace All is one undo step.
