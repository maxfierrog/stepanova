# Data embedded in the device binary

Third-party data that crates compile into Stepanova's binaries, beyond the
crates' own code licences.

## hayro (the PDF engine, from M-6)

- **Standard fonts** (`hayro-font`, `assets/Foxit*.pfb`): extracted from
  PDFium. Copyright 2014 PDFium Authors, original code copyright 2014 Foxit
  Software Inc.; BSD-style licence (PDFium's `LICENSE`).
- **Character maps** (`hayro-cmap`, `assets/cmaps.brotli`): Adobe's CMap
  resources, under the BSD-3-Clause licence in `assets/LICENSE.txt`.
- **ICC profiles** (`hayro-interpret`, `assets/`): the compact CMYK profile
  (Compact-ICC-Profiles) and `LAB.icc` (generated with LCMS2), both
  CC0-1.0; the CGATS characterization data under `CGATS_LICENSE.txt`.

## Type (`crates/draw/fonts/`, in the device's binary and the server's)

- **Inter** (`InterVariable.ttf`): the interface's type. Copyright 2016 The
  Inter Project Authors; SIL Open Font License 1.1 (`Inter-LICENSE.txt`).
- **Literata** (`Literata.ttf`, `Literata-Italic.ttf`, variable in weight
  and optical size): the reading type of agent replies. Copyright 2017 The
  Literata Project Authors; SIL Open Font License 1.1
  (`Literata-LICENSE.txt`).
