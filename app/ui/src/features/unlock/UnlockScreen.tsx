import { useQuery } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { BrandMark } from "@/features/shell/BrandMark";
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import { keys } from "@/lib/queries";
import type { OfflineInfo } from "@/lib/types";

type Props = {
  serverUrl: string;
  offline: OfflineInfo | null;
  onUnlocked: () => void;
};

export function UnlockScreen({ serverUrl, offline, onUnlocked }: Props) {
  const info = useQuery({ queryKey: keys.unlockInfo, queryFn: api.unlockInfo });
  const [recovery, setRecovery] = useState(false);
  const [secret, setSecret] = useState("");
  const [webdav, setWebdav] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const encrypted = info.data?.encrypted;
  const askSecret = encrypted !== false;
  const askWebdav = info.data?.needsWebdavPassword ?? false;
  const banner = info.data?.offline ?? offline;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (askSecret && !secret && (encrypted === true || recovery)) {
      return setError(recovery ? "Enter your recovery key." : "Enter your passphrase.");
    }
    if (askWebdav && !webdav) return setError("Enter your WebDAV password.");
    setError(null);
    setBusy(true);
    logUi("info", `unlock submitted (recovery=${recovery})`);
    try {
      await api.unlock({
        secret: askSecret && secret ? secret : null,
        webdavPassword: askWebdav ? webdav : null,
        recovery,
      });
      logUi("info", "unlock done");
      setSecret("");
      setWebdav("");
      onUnlocked();
    } catch (err) {
      const e = toCommandError(err);
      logUi("warn", `unlock failed (code=${e.code})`);
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex h-full items-center justify-center overflow-y-auto p-8">
      <form onSubmit={submit} className="flex w-full max-w-[400px] flex-col gap-5" noValidate>
        <div className="flex items-center gap-3">
          <BrandMark />
          <span className="text-[17px] font-semibold">Waystone</span>
        </div>
        <div className="flex flex-col gap-1">
          <h1 className="text-2xl font-semibold">Unlock Waystone</h1>
          {serverUrl && <span className="font-mono text-[13px] break-all text-muted-foreground">{serverUrl}</span>}
        </div>

        {banner && (
          <div role="alert" className="flex flex-col gap-2 rounded-lg border border-input bg-field p-4">
            <span className="font-medium text-warning">{banner.headline}</span>
            <span className="text-[13px] text-muted-foreground">{banner.detail}</span>
            <div>
              <Button type="button" variant="outline" size="sm" onClick={() => info.refetch()} disabled={info.isFetching}>
                Try again
              </Button>
            </div>
          </div>
        )}

        {info.isError && <p className="text-[13px] text-destructive">{errorMessage(info.error)}</p>}

        {askSecret && (
          <div className="flex flex-col gap-2">
            <Label htmlFor="unlock-secret">{recovery ? "Recovery key" : "Passphrase"}</Label>
            <Input
              id="unlock-secret"
              type={recovery ? "text" : "password"}
              value={secret}
              onChange={(e) => setSecret(e.target.value)}
              className={recovery ? "font-mono text-[13px]" : undefined}
              autoComplete="off"
              spellCheck={false}
              autoFocus
            />
            {encrypted == null && !recovery && (
              <span className="text-[13px] text-muted-foreground">Leave it empty if the server is not encrypted.</span>
            )}
          </div>
        )}
        {askWebdav && (
          <div className="flex flex-col gap-2">
            <Label htmlFor="unlock-webdav">WebDAV password</Label>
            <Input id="unlock-webdav" type="password" value={webdav} onChange={(e) => setWebdav(e.target.value)} />
          </div>
        )}
        {error && (
          <p role="alert" className="text-[13px] text-destructive">
            {error}
          </p>
        )}
        <Button type="submit" size="lg" disabled={busy}>
          Unlock
        </Button>
        {askSecret && (
          <button
            type="button"
            className="self-start text-[13px] text-link underline-offset-4 hover:underline focus-visible:outline-2 focus-visible:outline-ring"
            onClick={() => {
              setRecovery((r) => !r);
              setSecret("");
              setError(null);
            }}
          >
            {recovery ? "Use passphrase instead" : "Use recovery key instead"}
          </button>
        )}
      </form>
    </div>
  );
}
