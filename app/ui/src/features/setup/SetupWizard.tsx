import { useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { BrandMark } from "@/features/shell/BrandMark";
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import type { SetupOutcome } from "@/lib/types";
import { validateServerUrl } from "@/lib/validate";

type Props = {
  onDone: () => void;
  onVaultExists: (serverUrl: string) => void;
};

type Step = "server" | "encryption" | "result";

export function SetupWizard({ onDone, onVaultExists }: Props) {
  const [step, setStep] = useState<Step>("server");
  const [serverUrl, setServerUrl] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [encrypt, setEncrypt] = useState(false);
  const [passphrase, setPassphrase] = useState("");
  const [confirm, setConfirm] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<SetupOutcome | null>(null);

  const go = (next: Step) => {
    logUi("info", `setup step ${step} -> ${next}`);
    setError(null);
    setStep(next);
  };

  const submitServer = (e: FormEvent) => {
    e.preventDefault();
    const urlError = validateServerUrl(serverUrl);
    if (urlError) return setError(urlError);
    if (!username.trim()) return setError("Enter your WebDAV username.");
    if (!password) return setError("Enter your WebDAV password.");
    go("encryption");
  };

  const submitSetup = async (e: FormEvent) => {
    e.preventDefault();
    if (encrypt) {
      if (!passphrase) return setError("Choose a passphrase, or turn encryption off.");
      if (passphrase !== confirm) return setError("The passphrases don't match.");
    }
    setError(null);
    setBusy(true);
    logUi("info", `setup submitted (encrypt=${encrypt})`);
    try {
      const result = await api.setup({
        serverUrl: serverUrl.trim(),
        username: username.trim(),
        password,
        passphrase: encrypt ? passphrase : null,
      });
      logUi("info", `setup done (encrypted=${result.encrypted}, joined=${result.joined})`);
      setPassword("");
      setPassphrase("");
      setConfirm("");
      setOutcome(result);
      go("result");
    } catch (err) {
      const e = toCommandError(err);
      logUi("warn", `setup failed (code=${e.code})`);
      if (e.code === "vaultExists") {
        setPassword("");
        setPassphrase("");
        setConfirm("");
        onVaultExists(serverUrl.trim());
        return;
      }
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex h-full items-center justify-center overflow-y-auto p-8">
      <div className="flex w-full max-w-[440px] flex-col gap-6">
        <div className="flex items-center gap-3">
          <BrandMark />
          <span className="text-[17px] font-semibold">Waystone</span>
        </div>
        {step === "server" && (
          <form onSubmit={submitServer} className="flex flex-col gap-5" noValidate>
            <div className="flex flex-col gap-1">
              <h1 className="text-2xl font-semibold">Connect your server</h1>
              <p className="text-muted-foreground">Step 1 of 3. Waystone keeps your saves on your own WebDAV server.</p>
            </div>
            <div className="flex flex-col gap-2">
              <Label htmlFor="setup-url">Server URL</Label>
              <Input
                id="setup-url"
                value={serverUrl}
                onChange={(e) => setServerUrl(e.target.value)}
                placeholder="https://dav.example.com/waystone"
                className="font-mono text-[13px]"
                spellCheck={false}
                autoFocus
              />
            </div>
            <div className="flex flex-col gap-2">
              <Label htmlFor="setup-user">WebDAV username</Label>
              <Input id="setup-user" value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="username" />
            </div>
            <div className="flex flex-col gap-2">
              <Label htmlFor="setup-pass">WebDAV password</Label>
              <Input
                id="setup-pass"
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                autoComplete="current-password"
              />
            </div>
            {error && (
              <p role="alert" className="text-[13px] text-destructive">
                {error}
              </p>
            )}
            <Button type="submit" size="lg">
              Continue
            </Button>
          </form>
        )}

        {step === "encryption" && (
          <form onSubmit={submitSetup} className="flex flex-col gap-5" noValidate>
            <div className="flex flex-col gap-1">
              <h1 className="text-2xl font-semibold">Encryption</h1>
              <p className="text-muted-foreground">
                Step 2 of 3. With a passphrase, saves are encrypted on this PC before they reach the server.
              </p>
            </div>
            <div className="flex items-center gap-3">
              <Switch
                id="setup-encrypt"
                checked={encrypt}
                onCheckedChange={(v) => {
                  setEncrypt(v);
                  setError(null);
                }}
              />
              <Label htmlFor="setup-encrypt">Encrypt saves with a passphrase</Label>
            </div>
            {encrypt && (
              <>
                <div className="flex flex-col gap-2">
                  <Label htmlFor="setup-passphrase">Passphrase</Label>
                  <Input
                    id="setup-passphrase"
                    type="password"
                    value={passphrase}
                    onChange={(e) => setPassphrase(e.target.value)}
                    autoComplete="new-password"
                  />
                </div>
                <div className="flex flex-col gap-2">
                  <Label htmlFor="setup-confirm">Confirm passphrase</Label>
                  <Input
                    id="setup-confirm"
                    type="password"
                    value={confirm}
                    onChange={(e) => setConfirm(e.target.value)}
                    autoComplete="new-password"
                  />
                </div>
                <p className="text-[13px] text-muted-foreground">
                  Every device needs this passphrase to read your saves. You also get a recovery key in the next step.
                </p>
              </>
            )}
            {error && (
              <p role="alert" className="text-[13px] text-destructive">
                {error}
              </p>
            )}
            <div className="flex gap-2">
              <Button type="button" variant="outline" size="lg" onClick={() => go("server")} disabled={busy}>
                Back
              </Button>
              <Button type="submit" size="lg" className="flex-1" disabled={busy}>
                Set up
              </Button>
            </div>
            {busy && <p className="text-[13px] text-muted-foreground">Setting up the server. This can take a few seconds.</p>}
          </form>
        )}

        {step === "result" && outcome && <SetupResult outcome={outcome} onDone={onDone} />}
      </div>
    </div>
  );
}

function SetupResult({ outcome, onDone }: { outcome: SetupOutcome; onDone: () => void }) {
  const key = outcome.recoveryKey;
  if (!key) {
    return (
      <div className="flex flex-col gap-5">
        <div className="flex flex-col gap-1">
          <h1 className="text-2xl font-semibold">You're connected</h1>
          <p className="text-muted-foreground">
            {outcome.joined
              ? outcome.encrypted
                ? "Joined the encrypted server."
                : "Joined the server (unencrypted)."
              : outcome.encrypted
                ? "Server set up with encryption."
                : "Server set up without encryption."}
          </p>
        </div>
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
      <div className="flex flex-col gap-1">
        <h1 className="text-2xl font-semibold">Save your recovery key</h1>
        <p className="text-muted-foreground">
          Step 3 of 3. If you forget your passphrase, this key is the only way to unlock your saves. It is shown once.
        </p>
      </div>
      <code className="rounded-lg border border-input bg-field px-4 py-3 font-mono text-[15px] break-all select-all">{key}</code>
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
