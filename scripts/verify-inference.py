#!/usr/bin/env python3
"""On a K230 board, record deterministic nncase input and output digests."""

import argparse
import hashlib
import subprocess
import tempfile
from pathlib import Path


WIDTH, HEIGHT = 640, 360
MODELS = {320: 2100, 640: 8400}


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def fixtures(directory):
    # RGB planar, with an odd period across rows so resize/crop/stride errors
    # affect the tensor. Byte arithmetic uses no random or platform seed.
    ramp = bytes((29 * x + 17 * y + 53 * c) & 255
                 for c in range(3) for y in range(HEIGHT) for x in range(WIDTH))
    tiles = bytes(40 + 60 * ((x // 19 + 2 * (y // 13) + c) % 4)
                  for c in range(3) for y in range(HEIGHT) for x in range(WIDTH))
    for name, data in (("ramp", ramp), ("tiles", tiles)):
        path = directory / f"{name}.rgb"
        path.write_bytes(data)
        yield name, path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--models", type=Path,
                        default=Path("/root/app/object_detect_yolov8n"))
    parser.add_argument("--scene", type=Path, help="additional 640x360 planar RGB input")
    args = parser.parse_args()
    if args.scene and args.scene.stat().st_size != 3 * WIDTH * HEIGHT:
        parser.error("--scene must be exactly 691200 bytes (planar RGB)")

    print("fixture\tmodel\tinput_sha256\tmodel_sha256\ttensor_bytes\ttensor_sha256\tstdout_sha256",
          flush=True)
    with tempfile.TemporaryDirectory(prefix="k230-inference-") as tmp:
        directory = Path(tmp)
        inputs = list(fixtures(directory))
        if args.scene:
            inputs.append(("scene", args.scene))
        stdout = directory / "detections.csv"
        tensor = directory / "tensor.f32"
        for side, anchors in MODELS.items():
            model = args.models / f"yolov8n_{side}.kmodel"
            model_hash = digest(model)
            for name, image in inputs:
                tensor.unlink(missing_ok=True)
                with stdout.open("wb") as output:
                    subprocess.run(["k230-yolov8", "still-rgb", str(model), str(image),
                                    str(tensor)], stdout=output, check=True, timeout=30)
                size = tensor.stat().st_size
                if size != 84 * anchors * 4:
                    raise RuntimeError(f"{model.name}: unexpected tensor size {size}")
                print(name, model.name, digest(image), model_hash, size, digest(tensor),
                      digest(stdout), sep="\t", flush=True)


if __name__ == "__main__":
    main()
