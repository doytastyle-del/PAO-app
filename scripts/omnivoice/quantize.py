"""Quantises the exported backbone to int8: dynamic quantisation, per
channel, of its MatMul weights and its embedding tables (Gather) - the
617 MB omnivoice.onnx PAO reads. Per tensor was measurably worse; block-wise
MatMulNBits was slower on Apple silicon and no clearer.

    python -I quantize.py <fp32 omnivoice.onnx> <out omnivoice.onnx>
"""
import sys

from onnxruntime.quantization import QuantType, quantize_dynamic

src, dst = sys.argv[1:3]
quantize_dynamic(src, dst, weight_type=QuantType.QInt8, per_channel=True,
                 op_types_to_quantize=["MatMul", "Gather"])
