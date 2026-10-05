// generates the onnx protobuf types from the vendored `onnx-ml.proto` of onnx 1.23.1.

fn main() {
    protobuf_codegen::Codegen::new()
        .pure()
        .include("proto")
        .input("proto/onnx.proto")
        .cargo_out_dir("proto")
        .run_from_script();
}
