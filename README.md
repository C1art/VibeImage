# VibeImage

A light, fast image viewer for Windows 11, with a layer-based editor that opens only when you ask for it.

[What it can do so far](docs/SPEC.md)

## Install

Download the setup file from [Releases](https://github.com/C1art/VibeImage/releases). It isn't signed yet, so Windows may show a warning: choose "More info", then "Run anyway". HEIC, AVIF and camera RAW files need the free codec extensions from the Microsoft Store.

## Shortcuts

| Viewer | |
| --- | --- |
| Left, Right | Previous, next image |
| Mouse wheel, + and - | Zoom |
| 0, 1 | Fit, 100% |
| R, Shift+R | Rotate |
| H, V | Flip |
| Ctrl+S | Save the rotation |
| G, T | Gallery, filmstrip |
| F11 or F, F5 | Fullscreen, slideshow |
| Tab or I | Image details |
| E | Edit |
| Ctrl+W | Close the image |
| F1 | All shortcuts |

Hover over any button in the viewer or editor to see its shortcut.

## Build

Needs stable Rust. On Windows, also the Visual Studio C++ build tools, and Inno Setup 6 for the installer.

```
cargo run -p app -- image.png
cargo build --release
iscc installer\vibeimage.iss
```

## License

[MIT](LICENSE)

Removing backgrounds with AI downloads [BiRefNet](https://github.com/ZhengPeng7/BiRefNet) (MIT License) or [Silueta](https://github.com/xuebinqin/U-2-Net/issues/295), a smaller version of [U²-Net](https://github.com/xuebinqin/U-2-Net) (Apache License 2.0), from the releases of [rembg](https://github.com/danielgatis/rembg).
