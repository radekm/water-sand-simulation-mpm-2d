# Simulace vody a písku (MPM, 2D)

Fyzikální simulace vody, písku a jejich směsi metodou MPM (Material Point Method) ve 2D.

## Struktura

- `mpm-core` – simulační jádro, bez závislosti na grafice.
- `viewer` – okno s vizualizací simulace (eframe/egui).

## Spuštění

```
cargo run --release -p viewer
```

## Licence

zlib, viz soubor `LICENSE`.
