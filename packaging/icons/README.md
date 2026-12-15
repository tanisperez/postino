# Postino icon

`postino.svg` is the master (1.4.0, #312): a rounded indigo square with the request going out in
a straight line to the server, a green dot, and the response coming back in a curve. Its design
is the "App Icon" page of the design Artifact. `site/img/logo.svg` is a copy, and the app draws
it in the title bar, the welcome tab, the launcher and the About pane (`views/logo.rs`).

The PNG sizes under `png/` are generated from it and committed:

```
for s in 16 24 32 48 64 128 256 512 1024; do
  rsvg-convert -w $s -h $s postino.svg -o png/postino-$s.png
done
```

The Windows icons, `crates/postino-app/assets/postino.ico` (16 to 256) and `site/favicon.ico`
(16, 32, 48), and `site/img/icon-512.png` come from the same PNGs:

```
magick png/postino-{256,128,64,48,32,24,16}.png ../../crates/postino-app/assets/postino.ico
magick png/postino-{48,32,16}.png ../../site/favicon.ico
cp png/postino-512.png ../../site/img/icon-512.png
```

The macOS `.icns` is built from these PNGs at bundle time (`iconutil`, see `packaging/macos`).
