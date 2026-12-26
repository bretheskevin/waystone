import { useState, type FormEvent } from "react";
import { Brand } from "@/components/Brand";
import { Field } from "@/components/Field";
import { FormError } from "@/components/FormError";
import { TitleBlock } from "@/components/TitleBlock";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import type { SetupOutcome } from "@/lib/types";
import { SetupResult } from "./SetupResult";

type Props = {
  onDone: () => void;
  onVaultExists: (serverUrl: string) => void;
};

type Step = "server" | "encryption" | "result";

// Anonymous WebDAV servers (dufs, a LAN share) take no credentials, so both stay optional.
const CREDENTIALS_HINT = "Leave it empty if your server needs no sign-in.";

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

  const clearSecrets = () => {
    setPassword("");
    setPassphrase("");
    setConfirm("");
  };

  const submitServer = async (e: FormEvent) => {
    e.preventDefault();
    try {
      await api.checkServerUrl(serverUrl);
      go("encryption");
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const submitSetup = async (e: FormEvent) => {
    e.preventDefault();
    if (encrypt) {
      if (!passphrase) return setError("Choose a passphrase, or turn encryption off.");
      if (passphrase !== confirm) return setError("The passphrases don't match.");
    }
    setError(null);
    setBusy(true);
    logUi("info", `setup submitted (encrypt=${encrypt}, credentials=${username.trim() !== ""})`);
    try {
      const result = await api.setup({
        serverUrl: serverUrl.trim(),
        username: username.trim(),
        password,
        passphrase: encrypt ? passphrase : null,
      });
      logUi("info", `setup done (encrypted=${result.encrypted}, joined=${result.joined})`);
      clearSecrets();
      setOutcome(result);
      go("result");
    } catch (err) {
      const cmdErr = toCommandError(err);
      logUi("warn", `setup failed (code=${cmdErr.code})`);
      if (cmdErr.code === "vaultExists") {
        clearSecrets();
        onVaultExists(serverUrl.trim());
        return;
      }
      setError(errorMessage(cmdErr));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex h-full items-center justify-center overflow-y-auto p-8">
      <div className="flex w-full max-w-[440px] flex-col gap-6">
        <Brand />
        {step === "server" && (
          <form onSubmit={submitServer} className="flex flex-col gap-5" noValidate>
            <TitleBlock title="Connect your server">
              Step 1 of 3. Waystone keeps your saves on your own WebDAV server.
            </TitleBlock>
            <Field id="setup-url" label="Server URL">
              <Input
                id="setup-url"
                value={serverUrl}
                onChange={(e) => setServerUrl(e.target.value)}
                placeholder="https://dav.example.com/waystone"
                className="font-mono text-caption"
                spellCheck={false}
                autoFocus
              />
            </Field>
            <Field id="setup-user" label="WebDAV username" hint={CREDENTIALS_HINT}>
              <Input id="setup-user" value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="username" />
            </Field>
            <Field id="setup-pass" label="WebDAV password" hint={CREDENTIALS_HINT}>
              <Input
                id="setup-pass"
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                autoComplete="current-password"
              />
            </Field>
            <FormError message={error} />
            <Button type="submit" size="lg">
              Continue
            </Button>
          </form>
        )}

        {step === "encryption" && (
          <form onSubmit={submitSetup} className="flex flex-col gap-5" noValidate>
            <TitleBlock title="Encryption">
              Step 2 of 3. With a passphrase, saves are encrypted on this PC before they reach the server.
            </TitleBlock>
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
                <Field id="setup-passphrase" label="Passphrase">
                  <Input
                    id="setup-passphrase"
                    type="password"
                    value={passphrase}
                    onChange={(e) => setPassphrase(e.target.value)}
                    autoComplete="new-password"
                  />
                </Field>
                <Field
                  id="setup-confirm"
                  label="Confirm passphrase"
                  hint="Every device needs this passphrase to read your saves. You also get a recovery key in the next step."
                >
                  <Input
                    id="setup-confirm"
                    type="password"
                    value={confirm}
                    onChange={(e) => setConfirm(e.target.value)}
                    autoComplete="new-password"
                  />
                </Field>
              </>
            )}
            <FormError message={error} />
            <div className="flex gap-2">
              <Button type="button" variant="outline" size="lg" onClick={() => go("server")} disabled={busy}>
                Back
              </Button>
              <Button type="submit" size="lg" className="flex-1" disabled={busy}>
                Set up
              </Button>
            </div>
            {busy && <p className="text-caption text-muted-foreground">Setting up the server. This can take a few seconds.</p>}
          </form>
        )}

        {step === "result" && outcome && <SetupResult outcome={outcome} onDone={onDone} />}
      </div>
    </div>
  );
}
