import { Button } from "@/components/ui/button";
import { logUi } from "@/lib/api";
import { countOf } from "@/lib/format";
import { useDetected } from "@/lib/queries";
import { useDetectedBanner } from "./detectedBannerStore";

// Suggests the emulators found on this PC that are no source yet; it never adds one itself.
export function DetectedBanner({ onReview }: { onReview: () => void }) {
  const detected = useDetected();
  const dismissed = useDetectedBanner((s) => s.dismissed);
  const hide = useDetectedBanner((s) => s.dismiss);
  const found = detected.data?.length ?? 0;
  if (found === 0 || dismissed) return null;

  const review = () => {
    logUi("info", `detect: review ${found} found`);
    onReview();
  };

  const dismiss = () => {
    logUi("info", "detect: banner dismissed");
    hide();
  };

  return (
    <div className="mb-5 flex items-center gap-3 rounded-lg border border-border bg-panel px-4 py-3">
      <p className="flex-1">{countOf(found, "emulator")} found on this PC</p>
      <Button variant="outline" size="sm" onClick={review}>
        Review
      </Button>
      <Button variant="ghost" size="sm" onClick={dismiss}>
        Dismiss
      </Button>
    </div>
  );
}
