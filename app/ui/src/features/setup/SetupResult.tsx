import { toast } from "sonner";
import { TitleBlock } from "@/components/TitleBlock";
import { Button } from "@/components/ui/button";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import type { SetupOutcome } from "@/lib/types";

type Props = { outcome: SetupOutcome; onDone: () => void };

function connectedSentence({ joined, encrypted }: SetupOutcome): string {
  if (joined) return encrypted ? "Joined the encrypted server." : "Joined the server (unencrypted).";
  return encrypted ? "Server set up with encryption." : "Server set up without encryption.";
}

export function SetupResult({ outcome, onDone }: Props) {
  const key = outcome.recoveryKey;
  if (!key) {
    return (
      <div className="flex flex-col gap-5">
        <TitleBlock title="You're connected">{connectedSentence(outcome)}</TitleBlock>
        <Button size="lg" onClick={onDone}>
          Continue
        </Button>
      </div>
    );
  }

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(key);
      toast.success("Recovery key copied.");
    } catch {
      logUi("warn", "recovery key copy to the clipboard failed");
      toast.error("Couldn't copy. Select the key and copy it by hand.");
    }
  };

  const saveFile = async () => {
    try {
      const path = await api.saveRecoveryFile(key);
      logUi("info", "recovery key saved to file");
      toast.success(`Saved to ${path}`);
    } catch (err) {
      logUi("error", `recovery key save failed: ${errorMessage(err)}`);
      toast.error(errorMessage(err));
    }
  };

  return (
    <div className="flex flex-col gap-5">
      <TitleBlock title="Save your recovery key">
        Step 3 of 3. If you forget your passphrase, this key is the only way to unlock your saves. It is shown once.
      </TitleBlock>
      <code className="rounded-lg border border-input bg-field px-4 py-3 font-mono text-code break-all select-all">{key}</code>
      <div className="flex gap-2">
        <Button variant="outline" onClick={copy}>
          Copy
        </Button>
        <Button variant="outline" onClick={saveFile}>
          Save to file
        </Button>
      </div>
      <Button size="lg" onClick={onDone}>
        I saved it
      </Button>
    </div>
  );
}
