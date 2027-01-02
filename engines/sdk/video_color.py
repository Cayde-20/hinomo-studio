"""Convert frames between YUV and RGB so that the written video shows the colors of its source."""

from typing import NamedTuple

# Values of FFmpeg's AVColorSpace and AVColorRange.
BT709, BT601, SMPTE170M = 1, 5, 6
LIMITED_RANGE = 1
# Declared color space: the PyAV color space with the same matrix.
MATRICES = {BT709: BT709, 4: 4, BT601: BT601, SMPTE170M: BT601, 7: 7, 9: 9, 10: 9}


class VideoColor(NamedTuple):
    colorspace: int
    primaries: int
    transfer: int

    @property
    def matrix(self):
        return MATRICES[self.colorspace]

    def to_rgb(self, frame):
        return frame.to_ndarray(format="rgb24", src_colorspace=self.matrix)

    def from_rgb(self, av, pixels, context):
        frame = av.VideoFrame.from_ndarray(pixels, format="rgb24")
        return frame.reformat(format=context.pix_fmt, dst_colorspace=self.matrix)

    def describe(self, context):
        """Declare the colors of a YUV encoder. RGB has no matrix, so the final encode picks it."""
        if context.pix_fmt == "bgr0":
            return
        context.colorspace = self.colorspace
        context.color_primaries = self.primaries
        context.color_trc = self.transfer
        context.color_range = LIMITED_RANGE


def source_color(context):
    """Read the declared colors, or assume the ones that players use for the frame size.

    `MediaInfo::yuv_color` in crates/media follows the same rule.
    """
    colorspace = int(context.colorspace)
    if colorspace not in MATRICES:
        rgb = context.format is not None and context.format.is_rgb  # None: no frame was readable yet
        hd = context.width >= 1280 or context.height > 576
        colorspace = BT709 if rgb or hd else SMPTE170M
    return VideoColor(colorspace, int(context.color_primaries), int(context.color_trc))
