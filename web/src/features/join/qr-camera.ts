import type { DecodeQR } from 'qr/decode.js';

const FRAME_GAP_MS = 150;
/** Enough to read a code that fills a third of the picture, and quick to decode. */
const DECODE_WIDTH = 480;

/** Shows the rear camera in `video`; rejects if there is none or it is not allowed. */
export async function startCamera(video: HTMLVideoElement, signal: AbortSignal): Promise<void> {
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: false,
    video: { facingMode: 'environment' },
  });
  const stop = () => {
    for (const track of stream.getTracks()) {
      track.stop();
    }
  };
  if (signal.aborted) {
    stop();
    return;
  }
  signal.addEventListener('abort', stop);
  video.srcObject = stream;
  await video.play();
}

/** Calls `onText` for each code seen until `signal` is aborted. */
export async function readCodes(
  video: HTMLVideoElement,
  signal: AbortSignal,
  onText: (text: string) => void,
): Promise<void> {
  // The reader is a third of the app's code: load it only for those who scan.
  const { decodeQR } = await import('qr/decode.js');
  const context = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  while (context !== null && !signal.aborted) {
    const text = readFrame(video, context, decodeQR);
    if (text !== null) {
      onText(text);
    }
    await new Promise((resolve) => setTimeout(resolve, FRAME_GAP_MS));
  }
}

function readFrame(
  video: HTMLVideoElement,
  context: CanvasRenderingContext2D,
  decodeQR: DecodeQR,
): string | null {
  if (video.videoWidth === 0) {
    return null;
  }
  const width = Math.min(DECODE_WIDTH, video.videoWidth);
  const height = Math.round((video.videoHeight * width) / video.videoWidth);
  context.canvas.width = width;
  context.canvas.height = height;
  context.drawImage(video, 0, 0, width, height);
  try {
    return decodeQR(context.getImageData(0, 0, width, height));
  } catch {
    // Most frames hold no readable code.
    return null;
  }
}
