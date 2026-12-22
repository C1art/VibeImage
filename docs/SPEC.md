# VibeImage features

What exists so far. This is a record, not a plan: list only features that are done or being worked on, never ideas, scope or next steps.

- `[~]` in progress, with the branch name
- `[x]` done: works and is tested

## Viewer

Items marked "not tried on Windows" are written and compile for Windows, but nobody has used them there yet.

- [x] Open from the command line or by drag and drop
- [x] Open with the file dialog (not tried on Windows)
- [x] PNG, JPEG, GIF, WebP, BMP, TIFF, ICO
- [x] HEIC, AVIF and camera RAW through Windows codecs (not tried with real files)
- [x] Animated GIF, WebP and PNG, with pause
- [x] EXIF orientation and ICC colors
- [x] Clear messages for damaged, unsupported or oversized files
- [x] Fit, 100%, zoom at the cursor, pan, fullscreen
- [x] Checkerboard behind transparency; sharp pixels when zoomed in
- [x] Rotate and flip, and save the result to the file; JPEG without quality loss
- [x] Previous and next image in the folder, preloaded
- [x] Image details, including camera data
- [x] Copy image, copy path, paste image
- [x] Rename
- [x] Delete to the Recycle Bin, show in Explorer (not tried on Windows)
- [x] Recent files
- [x] Settings: theme, mouse wheel

## Editor

## App and release

- [x] Startup benchmark (no Windows results yet)
- [x] Windows CI: format, lint and tests on every code push to `dev`
