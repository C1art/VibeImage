# VibeImage features

What exists so far. This is a record, not a plan: list only features that are done or being worked on, never ideas, scope or next steps.

- `[~]` in progress, with the branch name
- `[x]` done: works and is tested

## Viewer

Items marked "not tried on Windows" are written and compile for Windows, but nobody has used them there yet.

- [x] Open from the command line or by drag and drop
- [x] Open with the file dialog (not tried on Windows)
- [x] PNG, JPEG, GIF, WebP, BMP, TIFF, ICO
- [x] SVG, and the flattened image of Photoshop files (PSD, PSB)
- [x] HEIC, AVIF and camera RAW through Windows codecs (not tried with real files)
- [x] Animated GIF, WebP and PNG, with pause
- [x] EXIF orientation and ICC colors
- [x] Clear messages for damaged, unsupported or oversized files
- [x] Fit, 100%, zoom at the cursor, pan, fullscreen
- [x] Checkerboard behind transparency
- [x] Smooth image when zoomed in, or sharp pixels as a setting; always sharp in the editor
- [x] Rotate and flip, and save the result to the file; JPEG without quality loss
- [x] Previous and next image in the folder, preloaded
- [x] Notices when another program changes, adds or deletes images
- [x] Gallery of a folder, filmstrip and slideshow
- [x] Convert and resize many images at once
- [~] Print (`dev`, not tried on Windows)
- [x] Image details, including camera data
- [x] Copy image, copy path, paste image
- [x] Rename
- [x] Delete to the Recycle Bin, show in Explorer (not tried on Windows)
- [x] Recent files
- [x] Start screen with recent files, open, new canvas and shortcuts
- [x] Controls beside the image, or over it and fading while the mouse rests
- [x] Overview of all shortcuts
- [x] Settings: color, language, one or many windows, mouse wheel, fading controls, filmstrip, update check

## Editor

- [x] Opens on request for the current image, a pasted image or a new canvas
- [x] Undo and redo of every edit; originals are never changed
- [x] Layered project files (`.vibe`), and a question before unsaved changes are lost
- [x] Tooltips on every control, and an overview of all shortcuts
- [x] Remembers tool and export settings
- [x] Export as PNG, JPEG, WebP (lossless), BMP or TIFF, with quality and size
- [x] Image layers: add with the file dialog, drag and drop or paste
- [x] Reorder, rename, duplicate, hide, delete and merge layers, with thumbnails; opacity and 11 blend modes
- [x] Move, scale, rotate, flip and align layers, with exact numbers; snapping to the canvas and other layers
- [x] Outline and shadow for layers
- [x] Crop with fixed proportions and straightening; resize, rotate or flip the image; resize the canvas or fit it to the layers
- [x] Levels and curves, with a histogram and automatic levels
- [x] Light and color adjustments, blur, sharpen, black and white, invert
- [x] Rectangle, ellipse, freeform and magic wand selection: add, subtract, move, invert
- [x] Copy, cut, clear, crop, fill, blur or pixelate the selection; painting stays inside it
- [x] Text with installed fonts, size, style, color and alignment
- [x] Rectangles with sharp or round corners, ellipses, lines and arrows
- [x] Brush and eraser with straight lines, color picker, recent colors
- [x] Clone tool, and healing of spots and scratches
- [x] Layer masks, made from a selection or painted with brush and eraser
- [x] Remove the background with a mask, also straight from the viewer: with AI (BiRefNet for quality, Silueta for speed; downloaded on first use after asking, run on the PC; not tried on Windows) or simple for plain backgrounds; only inside the selection if there is one
- [x] Edges of such masks can be moved, softened and cleaned from the old background's colors; the brush shows hidden parts while bringing them back
- [x] New background behind a masked layer: a color, an image, or the old one blurred

## App and release

- [x] Dark look shared with VibePlayer, in seven colors that the app icon follows (icon changes not tried on Windows)
- [x] Every file in its own window, or all in the same one (not tried on Windows)
- [x] Window size and position are remembered (not tried on Windows)
- [x] English, German, Spanish and French, following Windows or chosen in the settings (translations not reviewed by native speakers)
- [x] Startup benchmark (no Windows results yet)
- [x] Windows CI: format, lint and tests on every code push to `dev`
- [x] App icon and version info
- [x] Installer for the current user, with "Open with" entries and project file association (Windows CI installs, starts and uninstalls it; nobody has used it by hand yet)
- [x] Merging a new version into `main` builds and publishes a GitHub release
- [~] Update check at every start or on request: offers the new installer, shows what is new, and can skip a version (`dev`, installing an update has not been tried)
