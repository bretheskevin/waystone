import { useState, type FormEvent } from "react";
import { Brand } from "@/components/Brand";
import { Field } from "@/components/Field";
import { FormError } from "@/components/FormError";
import { TitleBlock } from "@/components/TitleBlock";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import { NO_SIGN_IN_HINT } from "@/lib/hints";
import { UserStep } from "./UserStep";

type Props = {
  onDone: () => void;
};

export function SetupWizard({ onDone }: Props) {
  const [serverUrl, setServerUrl] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [step, setStep] = useState<"server" | "user">("server");

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    setBusy(true);
    try {
      await api.checkServerUrl(serverUrl);
      logUi("info", `setup submitted (credentials=${username.trim() !== ""})`);
      await api.setup({ serverUrl: serverUrl.trim(), username: username.trim(), webdavPassword: password });
      logUi("info", "setup done, asking who is playing");
      setPassword("");
      setStep("user");
    } catch (err) {
      const cmdErr = toCommandError(err);
      logUi("warn", `setup failed (code=${cmdErr.code})`);
      setError(errorMessage(cmdErr));
    } finally {
      setBusy(false);
    }
  };

  if (step === "user") return <UserStep onDone={onDone} />;

  return (
    <div className="flex h-full items-center justify-center overflow-y-auto p-8">
      <div className="flex w-full max-w-[440px] flex-col gap-6">
        <Brand />
        <form onSubmit={submit} className="flex flex-col gap-5" noValidate>
          <TitleBlock title="Connect your server">Waystone keeps your saves on your own WebDAV server.</TitleBlock>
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
          <Field id="setup-user" label="WebDAV username" hint={NO_SIGN_IN_HINT}>
            <Input id="setup-user" value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="username" />
          </Field>
          <Field id="setup-pass" label="WebDAV password">
            <Input
              id="setup-pass"
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              autoComplete="current-password"
            />
          </Field>
          <FormError message={error} />
          <Button type="submit" size="lg" disabled={busy}>
            Connect
          </Button>
          {busy && <p className="text-caption text-muted-foreground">Checking the server. This can take a few seconds.</p>}
        </form>
      </div>
    </div>
  );
}
