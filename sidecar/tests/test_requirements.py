from pathlib import Path


def test_runtime_dependencies_include_optional_app_paths():
    root = Path(__file__).resolve().parents[1]
    requirements = "\n".join(
        path.read_text() for path in root.glob("requirements*.txt")
    )

    for package in (
        "language-tool-python",
        "onnx-asr",
        "pynput",
        "requests",
        "sounddevice",
        "webrtcvad-wheels",
    ):
        assert package in requirements
