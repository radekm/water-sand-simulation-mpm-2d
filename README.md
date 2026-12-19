# Simulace vody a písku (MPM, 2D)

Fyzikální simulace vody, písku a jejich směsi metodou MPM (Material Point Method) ve 2D.

## Struktura

- `mpm-core` – simulační jádro, bez závislosti na grafice.
- `viewer` – okno s vizualizací simulace (eframe/egui).

## Spuštění

```
cargo run --release -p viewer
```

## Testy

```
cargo test --release
```

## Dokumentace

- [Voda metodou MLS-MPM](docs/voda-mls-mpm.md)

## Licence

zlib, viz soubor `LICENSE`.

Font Inter (`viewer/fonts/`) je pod licencí SIL Open Font License 1.1, viz `viewer/fonts/OFL.txt`.
