import { useState } from "react";
import { FormError } from "@/components/FormError";
import { Button } from "@/components/ui/button";
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import { reportFailure } from "@/lib/notify";
import type { DetectedSource } from "@/lib/types";

// Recognizes the emulator app the user picks (never run) and hands what it found to the form.
export function EmulatorAppPicker({ onDetected }: { onDetected: (d: DetectedSource) => void }) {
  const [picking, setPicking] = useState(false);
  const [invalid, setInvalid] = useState<string | null>(null);

  const pickApp = async () => {
    setInvalid(null);
    setPicking(true);
    try {
      const app = await api.pickEmulatorApp();
      if (!app) {
        logUi("info", "detect: emulator app picker closed");
        return;
      }
      onDetected(await api.detectFromExecutable(app));
    } catch (err) {
      const e = toCommandError(err);
      if (e.code === "invalid") {
        logUi("warn", `detect: executable not recognized: ${e.message}`);
        setInvalid(errorMessage(e));
      } else {
        reportFailure("emulator app detection", e);
      }
    } finally {
      setPicking(false);
    }
  };

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center justify-between gap-3">
        <span className="text-caption text-muted-foreground">Not listed? Point to the emulator itself.</span>
        <Button type="button" variant="outline" size="sm" onClick={pickApp} disabled={picking}>
          Choose emulator app…
        </Button>
      </div>
      <FormError message={invalid} />
    </div>
  );
}
