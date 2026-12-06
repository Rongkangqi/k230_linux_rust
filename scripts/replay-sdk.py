#!/usr/bin/env python3
"""Compile the pinned SDK's C++ postprocessing methods and compare CSV."""
import os
import random
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

source = Path(sys.argv[1]) / "buildroot-overlay/package/ai_demo/object_detect_yolov8n/ob_det.cc"
rust = str(Path(sys.argv[2]).resolve(strict=True))
original = source.read_text()
post = original.split("void OBDet::post_process(", 1)[1].split("void OBDet::draw_detections", 1)[0]
nms = original.split("void OBDet::nms_boxes(", 1)[1]
fixture = r"""
#include <algorithm>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <string>
#include <vector>
using namespace std;
struct FrameSize { int width, height; };
namespace cv {
struct Point { int x = 0; };
struct Rect {
    int x, y, width, height;
    Rect() = default;
    Rect(int x, int y, int width, int height): x(x), y(y), width(width), height(height) {}
};
struct Scalar { Scalar(int=0, int=0, int=0) {} };
struct Mat {
    int columns;
    float *data;
    Mat(int, int cols, int, float *ptr): columns(cols), data(ptr) {}
};
void minMaxLoc(Mat scores, double*, double* maximum, Point*, Point* location) {
    auto ptr = max_element(scores.data, scores.data + scores.columns);
    *maximum = *ptr;
    location->x = ptr - scores.data;
}
}
using cv::Rect;
using cv::minMaxLoc;
constexpr int CV_32FC1 = 5;
struct ScopedTiming { ScopedTiming(const string&, int) {} };
struct BBOX { Rect box; float confidence; int index; };
struct Detection { int class_id; float confidence; cv::Scalar color; string className; Rect box; };
struct OBDet {
    string model_name_ = "OBDet";
    int debug_mode_ = 0, rows_det, dimensions_det;
    float score_thres = 0.5f, nms_thres = 0.6f;
    float *output_det;
    vector<float*> p_outputs_;
    vector<vector<int>> input_shapes_;
    vector<string> classes;
    void post_process(FrameSize, vector<Detection>&);
    void nms_boxes(vector<Rect>&, vector<float>&, float, float, vector<int>&);
    float get_iou_value(Rect, Rect);
};
int main(int argc, char** argv) {
    if (argc != 2) return 2;
    ifstream input(argv[1], ios::binary | ios::ate);
    auto length = input.tellg();
    if (length <= 0 || (length % (6 * sizeof(float))) != 0) return 2;
    vector<float> tensor(length / sizeof(float)), transposed(tensor.size());
    input.seekg(0);
    input.read(reinterpret_cast<char*>(tensor.data()), length);
    if (!input) return 2;
    OBDet ref;
    ref.rows_det = tensor.size() / 6;
    ref.dimensions_det = 6;
    ref.classes = {"zero", "one"};
    ref.input_shapes_ = {{1, 3, 320, 320}};
    ref.output_det = transposed.data();
    ref.p_outputs_ = {tensor.data()};
    vector<Detection> hits;
    ref.post_process({640, 360}, hits);
    cout << "class,score,x,y,width,height\n";
    for (const auto& hit : hits)
        cout << hit.class_id << ',' << fixed << setprecision(6) << hit.confidence << ','
             << hit.box.x << ',' << hit.box.y << ',' << hit.box.width << ',' << hit.box.height << '\n';
}
"""

with tempfile.TemporaryDirectory(prefix="k230-replay-") as temp:
    temp = Path(temp)
    cpp = temp / "replay.cc"
    exe = temp / "replay"
    cpp.write_text(fixture + "\nvoid OBDet::post_process(" + post + "void OBDet::nms_boxes(" + nms)
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++17", "-O2", str(cpp), "-o", str(exe)], check=True)
    rng = random.Random(230)
    for case in range(12):
        count = case * 13 + 3
        scores = [value / 10000 for value in rng.sample(range(1000, 9900), count * 2)]
        data = (
            [rng.randint(-20, 340) for _ in range(count * 2)]
            + [rng.randint(2, 180) for _ in range(count * 2)]
            + scores
        )
        if case == 0:
            # Two highly overlapping boxes in different classes, and one
            # candidate with confidence exactly at the threshold.
            data = [100, 101, 101, 100, 100, 101, 60, 60, 60, 50, 50, 50,
                    0.92, 0.33, 0.5, 0.1, 0.7, 0.42]
        path = temp / "tensor.f32"
        path.write_bytes(struct.pack(f"<{len(data)}f", *data))
        expected = subprocess.check_output([str(exe), str(path)], text=True)
        actual = subprocess.check_output([rust, "replay", str(path), "320", "640", "360",
                                          "2", "0.5", "0.6"], text=True)
        if expected != actual:
            raise SystemExit(f"Parity mismatch in case {case}\nSDK:\n{expected}\nRust:\n{actual}")
    print("12/12 C++ SDK / Rust replay cases matched")
