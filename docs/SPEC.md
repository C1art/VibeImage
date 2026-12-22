# VibeImage feature spec

What VibeImage does, and what is built so far. How it is built is covered in `CLAUDE.md`.

**Scope status: draft, not yet agreed.**

- `[ ]` planned, `[~]` in progress (add the branch name), `[x]` done: merged into `dev` and tested
- Update a feature's mark in the same commit as the work itself.
- Agree scope changes with the owner before adding, removing or moving a feature.

## 1. Viewer

### Opening
- [ ] Open from the command line, Explorer, a file dialog, or drag and drop
- [ ] PNG, JPEG, GIF, WebP, BMP, TIFF, ICO
- [ ] HEIC, AVIF and camera RAW, when Windows has the codec; otherwise say what is missing
- [ ] Animated GIF and WebP playback, with pause
- [ ] Correct EXIF orientation and ICC colors
- [ ] Clear message for corrupt, unsupported or oversized files
- [ ] Startup benchmark

### Viewing
- [ ] Fit to window, 100%, zoom at the cursor, pan
- [ ] Smooth when zoomed out, sharp pixels when zoomed far in
- [ ] Checkerboard behind transparency
- [ ] Rotate and flip the view, without changing the file
- [ ] Fullscreen
- [ ] Dark and light theme, following Windows by default

### Browsing
- [ ] Previous and next image in the folder, in Explorer's name order, with neighbors preloaded
- [ ] Info panel: size, format, file details, camera metadata
- [ ] Copy image, copy path, paste an image from the clipboard
- [ ] Show in Explorer, rename, delete to the Recycle Bin
- [ ] Recent files

## 2. Editor

### Document
- [ ] Open the current image in the editor, or start a blank canvas
- [ ] Undo and redo for every edit
- [ ] Save and reopen layered projects
- [ ] Export PNG, JPEG, WebP, BMP and TIFF, with quality and size options
- [ ] Warn before losing unsaved changes, layers, quality or metadata

### Layers
- [ ] Add images as layers: file dialog, drag and drop, paste
- [ ] Reorder, rename, duplicate, delete, show and hide, merge
- [ ] Opacity and basic blend modes: normal, multiply, screen, overlay, darken, lighten
- [ ] Move, scale, rotate and flip, with snapping to edges and centers

### Editing
- [ ] Crop with aspect ratio presets, and straighten
- [ ] Resize the image, resize the canvas
- [ ] Adjustments: brightness, contrast, exposure, saturation, temperature, tint, highlights, shadows
- [ ] Filters: blur, sharpen, grayscale
- [ ] Rectangle and ellipse selection: copy, cut, delete, crop to selection
- [ ] Text layers: font, size, color, alignment
- [ ] Shapes: rectangle, ellipse, line, arrow
- [ ] Brush and eraser: size, hardness, color

## 3. App and release

- [ ] Settings: theme, mouse wheel behavior, update check
- [ ] Keyboard shortcuts for all common actions
- [ ] Installer with optional file associations
- [ ] Tagged versions publish the installer to GitHub Releases
- [ ] Update check that offers to download the new installer

## Not in the first version

Layer masks, freeform and magic wand selection, healing and clone tools, curves and levels, batch processing, filmstrip and gallery views, SVG, PSD, printing, plugins, cloud features, AI features, languages other than English.
