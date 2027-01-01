"""Check digitization against the archived PDF for Kim et al. (2022), Fig. 7 HC."""

import argparse
import csv
import subprocess
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory

SOURCE = "https://pmc-oa-opendata.s3.amazonaws.com/PMC9332757.1/PMC9332757.1.pdf"
HASH = "373e93b2dc5d6f29926a82e48ea54b5b0766af2fe333a84859f394bcb97dd8ed"
FRAME = (88.326531, 470.797030, 61.329787, 318.891304)  # left, right, top, bottom


def read_markers():
    with Path(__file__).with_name("kim_hc.csv").open(newline="") as stream:
        return [
            (int(row["x_mm"]), float(row["cx_px"]), float(row["cy_px"]))
            for row in csv.DictReader(stream)
        ]


def digitize(pdf):
    """Optional source check. Search for blue circles without using any field predictions."""
    import numpy as np
    from PIL import Image

    if sha256(pdf.read_bytes()).hexdigest() != HASH:
        raise ValueError("Unexpected source PDF")
    with TemporaryDirectory() as tmp:
        base = Path(tmp) / "fig"
        subprocess.run(["pdfimages", "-f", "9", "-l", "9", "-png", pdf, base], check=True)
        im = np.asarray(Image.open(Path(tmp) / "fig-000.png")).astype(float)
    if im.shape != (837, 1604, 3):
        raise ValueError("Unexpected Figure 7 dimensions")

    def axis(line, center):
        index = np.arange(center - 2, center + 3)
        return np.average(index, weights=255 - line[index])

    frame = [axis(im[100, :, 0], x) for x in (88, 471)]
    frame += [axis(im[:, 100, 0], y) for y in (61, 319)]
    if not np.allclose(FRAME, frame, atol=1e-5, rtol=0):
        raise ValueError("Unexpected frame coordinates")
    left, right, _, _ = frame
    # Red, white and gray are rejected because their blue and green channels are equal.
    blue = np.maximum(im[:, :, 2] - im[:, :, 1], 0) / 255
    for mm in range(-150, 151, 10):
        x0 = left + (mm + 400) / 800 * (right - left)
        gridx = np.arange(x0 - 1.6, x0 + 1.6, 0.1)
        gridy = np.arange(111.0, 150.01, 0.1)
        ix = np.arange(int(x0) - 7, int(x0) + 8)
        iy = np.arange(105, 158)
        marker = blue[iy[:, None], ix]
        yy, xx = np.where(marker > 0)
        d = np.hypot(gridx[:, None, None] - ix[xx], gridy[None, :, None] - iy[yy])
        score = np.exp(-0.5 * ((d - 3.63) / 0.55) ** 2) @ marker[yy, xx]
        i, j = np.unravel_index(score.argmax(), score.shape)
        if score[i, j] < 5:
            raise ValueError(f"No marker at {mm} mm")
        yield mm, round(float(gridx[i]), 2), round(float(gridy[j]), 2)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pdf", type=Path, help=SOURCE)
    if list(digitize(parser.parse_args().pdf)) != read_markers():
        raise ValueError("Marker mismatch between source and CSV")
    print("Verified 31 experimental markers against the archived PDF")
