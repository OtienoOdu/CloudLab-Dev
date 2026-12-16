import React from "react";
import jsQR from "jsqr";
import { Camera, Flashlight, ImageUp, Loader2, X } from "lucide-react";

interface BarcodeDetectorLike {
  detect(source: CanvasImageSource): Promise<Array<{ rawValue?: string }>>;
}

interface QrScannerModalProps {
  open: boolean;
  onClose: () => void;
  onScan: (rawText: string) => void;
}

export function QrScannerModal({ open, onClose, onScan }: QrScannerModalProps) {
  const videoRef = React.useRef<HTMLVideoElement | null>(null);
  const canvasRef = React.useRef<HTMLCanvasElement | null>(null);
  const streamRef = React.useRef<MediaStream | null>(null);
  const fileInputRef = React.useRef<HTMLInputElement | null>(null);
  const scannedRef = React.useRef(false);

  const [status, setStatus] = React.useState<"starting" | "scanning" | "error">("starting");
  const [errorMsg, setErrorMsg] = React.useState("");
  const [torchSupported, setTorchSupported] = React.useState(false);
  const [torchOn, setTorchOn] = React.useState(false);

  const stopCamera = React.useCallback(() => {
    const stream = streamRef.current;
    if (stream) {
      stream.getTracks().forEach((t) => {
        try {
          t.stop();
        } catch {
          // ignore
        }
      });
      streamRef.current = null;
    }
    if (videoRef.current) {
      videoRef.current.srcObject = null;
    }
    setTorchOn(false);
    setTorchSupported(false);
  }, []);

  const handleDetected = React.useCallback(
    (value: string) => {
      if (scannedRef.current) return;
      const trimmed = value.trim();
      if (!trimmed) return;
      scannedRef.current = true;
      try {
        navigator.vibrate?.(45);
      } catch {
        // ignore unsupported vibration
      }
      stopCamera();
      onScan(trimmed);
    },
    [onScan, stopCamera]
  );

  React.useEffect(() => {
    if (!open) {
      stopCamera();
      return;
    }

    scannedRef.current = false;
    setStatus("starting");
    setErrorMsg("");

    let cancelled = false;
    let timerId: number | null = null;

    const startCamera = async () => {
      if (!navigator.mediaDevices?.getUserMedia) {
        setStatus("error");
        setErrorMsg(
          "Camera streaming is unavailable in this environment. Use 'Pick QR Image' or paste the pairing link."
        );
        return;
      }

      try {
        const stream = await navigator.mediaDevices.getUserMedia({
          video: {
            facingMode: { ideal: "environment" },
            width: { ideal: 1280 },
            height: { ideal: 720 },
          },
          audio: false,
        });

        if (cancelled) {
          stream.getTracks().forEach((t) => t.stop());
          return;
        }

        streamRef.current = stream;

        const videoTrack = stream.getVideoTracks()[0];
        if (videoTrack && typeof videoTrack.getCapabilities === "function") {
          const caps = videoTrack.getCapabilities() as MediaTrackCapabilities & {
            torch?: boolean;
            focusMode?: string[];
          };
          if (caps.torch) {
            setTorchSupported(true);
          }
          if (Array.isArray(caps.focusMode) && caps.focusMode.includes("continuous")) {
            try {
              await videoTrack.applyConstraints({
                advanced: [{ focusMode: "continuous" } as MediaTrackConstraintSet],
              });
            } catch {
              // ignore unsupported focus constraint
            }
          }
        }

        const video = videoRef.current;
        if (!video) return;
        video.srcObject = stream;
        video.setAttribute("playsinline", "true");
        await video.play();
        if (cancelled) return;

        setStatus("scanning");

        // Prefer native Android/Chrome BarcodeDetector if available, with jsQR universal fallback
        let detector: BarcodeDetectorLike | null = null;
        const win = window as unknown as {
          BarcodeDetector?: new (opts: { formats: string[] }) => BarcodeDetectorLike;
        };
        if (typeof win.BarcodeDetector === "function") {
          try {
            detector = new win.BarcodeDetector({ formats: ["qr_code"] });
          } catch {
            detector = null;
          }
        }

        const tick = async () => {
          if (cancelled || scannedRef.current) return;
          const v = videoRef.current;
          const c = canvasRef.current;
          if (v && c && v.readyState >= 2 && v.videoWidth > 0 && v.videoHeight > 0) {
            try {
              if (detector) {
                const hits = await detector.detect(v);
                const val = hits.find((h) => h.rawValue)?.rawValue;
                if (val) {
                  handleDetected(val);
                  return;
                }
              }
              // Downscale moderately for fast, reliable jsQR decoding (attempt both normal & inverted)
              const maxDim = 960;
              const scale = Math.min(1, maxDim / Math.max(v.videoWidth, v.videoHeight));
              const w = Math.max(1, Math.floor(v.videoWidth * scale));
              const h = Math.max(1, Math.floor(v.videoHeight * scale));
              if (c.width !== w || c.height !== h) {
                c.width = w;
                c.height = h;
              }
              const ctx = c.getContext("2d", { willReadFrequently: true });
              if (ctx) {
                ctx.drawImage(v, 0, 0, w, h);
                const imgData = ctx.getImageData(0, 0, w, h);
                const code = jsQR(imgData.data, w, h, { inversionAttempts: "attemptBoth" });
                if (code?.data) {
                  handleDetected(code.data);
                  return;
                }
              }
            } catch {
              // Ignore transient frame read error
            }
          }
          if (!cancelled && !scannedRef.current) {
            timerId = window.setTimeout(tick, 140);
          }
        };

        timerId = window.setTimeout(tick, 200);
      } catch (err) {
        if (cancelled) return;
        setStatus("error");
        const msg =
          err instanceof Error ? err.message : "Camera permission was denied or unavailable.";
        setErrorMsg(
          `Could not access camera: ${msg}. Grant camera permission in device Settings or pick a QR screenshot below.`
        );
      }
    };

    void startCamera();

    return () => {
      cancelled = true;
      if (timerId !== null) window.clearTimeout(timerId);
      stopCamera();
    };
  }, [open, handleDetected, stopCamera]);

  const toggleTorch = async () => {
    const track = streamRef.current?.getVideoTracks()[0];
    if (!track) return;
    const next = !torchOn;
    try {
      await track.applyConstraints({
        advanced: [{ torch: next } as MediaTrackConstraintSet],
      });
      setTorchOn(next);
    } catch {
      // ignore if unsupported
    }
  };

  const handleImageUpload = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    setErrorMsg("");
    try {
      const bitmap = await createImageBitmap(file);
      const canvas = document.createElement("canvas");
      const maxDim = 1280;
      const scale = Math.min(1, maxDim / Math.max(bitmap.width, bitmap.height));
      canvas.width = Math.max(1, Math.floor(bitmap.width * scale));
      canvas.height = Math.max(1, Math.floor(bitmap.height * scale));
      const ctx = canvas.getContext("2d");
      if (!ctx) throw new Error("Canvas context unavailable");
      ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
      const imgData = ctx.getImageData(0, 0, canvas.width, canvas.height);
      const code = jsQR(imgData.data, canvas.width, canvas.height);
      bitmap.close?.();
      if (!code?.data) {
        setErrorMsg("No QR code found in that image. Try cropping closer to the CloudLab QR.");
        return;
      }
      handleDetected(code.data);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Failed to read QR from image.");
    }
  };

  if (!open) return null;

  return (
    <div className="fixed inset-0 z-50 flex flex-col bg-black text-white">
      {/* Top Bar */}
      <div
        className="flex items-center justify-between px-4 py-3 bg-black/80 backdrop-blur border-b border-white/10"
        style={{ paddingTop: "max(0.75rem, env(safe-area-inset-top))" }}
      >
        <div className="flex items-center gap-2">
          <Camera className="h-4 w-4 text-brand-text" />
          <span className="text-sm font-semibold">Scan CloudLab Pairing QR</span>
        </div>
        <div className="flex items-center gap-2">
          {torchSupported && (
            <button
              type="button"
              onClick={() => void toggleTorch()}
              className={`flex h-9 w-9 items-center justify-center rounded-full border transition-colors ${
                torchOn
                  ? "border-amber-400 bg-amber-500/20 text-amber-300"
                  : "border-white/15 bg-white/10 text-white"
              }`}
              aria-label="Toggle flashlight"
            >
              <Flashlight className="h-4 w-4" />
            </button>
          )}
          <button
            type="button"
            onClick={() => {
              stopCamera();
              onClose();
            }}
            className="flex h-9 w-9 items-center justify-center rounded-full border border-white/15 bg-white/10 text-white"
            aria-label="Close scanner"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Camera Viewfinder */}
      <div className="relative flex-1 overflow-hidden bg-black flex items-center justify-center">
        <video
          ref={videoRef}
          muted
          playsInline
          className="h-full w-full object-cover"
        />
        <canvas ref={canvasRef} className="hidden" />

        {/* Viewfinder Overlay */}
        {status !== "error" && (
          <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center">
            <div className="relative h-64 w-64 rounded-2xl shadow-[0_0_0_9999px_rgba(0,0,0,0.58)]">
              <div className="absolute -left-0.5 -top-0.5 h-8 w-8 rounded-tl-2xl border-l-4 border-t-4 border-brand" />
              <div className="absolute -right-0.5 -top-0.5 h-8 w-8 rounded-tr-2xl border-r-4 border-t-4 border-brand" />
              <div className="absolute -bottom-0.5 -left-0.5 h-8 w-8 rounded-bl-2xl border-b-4 border-l-4 border-brand" />
              <div className="absolute -bottom-0.5 -right-0.5 h-8 w-8 rounded-br-2xl border-b-4 border-r-4 border-brand" />
              {status === "starting" && (
                <div className="flex h-full w-full flex-col items-center justify-center gap-2 text-xs text-white/80">
                  <Loader2 className="h-6 w-6 animate-spin text-brand" />
                  <span>Starting camera...</span>
                </div>
              )}
            </div>
            <p className="mt-6 max-w-xs text-center text-xs text-white/85 px-4">
              Point your camera at the QR code shown in <strong>CloudLab Desktop → Settings → Mobile Companion</strong>.
            </p>
          </div>
        )}

        {/* Error Overlay */}
        {status === "error" && (
          <div className="absolute inset-0 flex flex-col items-center justify-center bg-canvas/95 p-6 text-center">
            <Camera className="h-10 w-10 text-ink-muted mb-3" />
            <div className="text-sm font-semibold text-ink">Camera Unavailable</div>
            <p className="mt-2 max-w-xs text-xs leading-relaxed text-ink-secondary">
              {errorMsg}
            </p>
          </div>
        )}
      </div>

      {/* Bottom Controls */}
      <div
        className="flex flex-col gap-2 bg-black/90 px-4 py-4 border-t border-white/10"
        style={{ paddingBottom: "max(1rem, env(safe-area-inset-bottom))" }}
      >
        {errorMsg && status !== "error" && (
          <div className="rounded-lg bg-red-500/20 border border-red-500/40 px-3 py-2 text-xs text-red-200">
            {errorMsg}
          </div>
        )}
        <input
          ref={fileInputRef}
          type="file"
          accept="image/*"
          onChange={(e) => void handleImageUpload(e)}
          className="hidden"
        />
        <button
          type="button"
          onClick={() => fileInputRef.current?.click()}
          className="flex w-full items-center justify-center gap-2 rounded-lg border border-white/20 bg-white/10 py-2.5 text-xs font-medium text-white active:bg-white/20"
        >
          <ImageUp className="h-4 w-4" />
          Scan QR from Photo / Screenshot
        </button>
      </div>
    </div>
  );
}
