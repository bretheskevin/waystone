import { useQuery } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { Brand } from "@/components/Brand";
import { Field } from "@/components/Field";
import { FormError } from "@/components/FormError";
import { TitleBlock } from "@/components/TitleBlock";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import { displayHost } from "@/lib/format";
import { NO_SIGN_IN_HINT } from "@/lib/hints";
import { keys } from "@/lib/queries";
import type { OfflineInfo } from "@/lib/types";

type Props = {
  serverUrl: string;
  offline: OfflineInfo | null;
  onSignedIn: () => void;
};

export function SignInScreen({ serverUrl, offline, onSignedIn }: Props) {
  const info = useQuery({ queryKey: keys.signInInfo, queryFn: api.signInInfo });
  const [webdav, setWebdav] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const askWebdav = info.data?.needsWebdavPassword ?? false;
  const banner = info.data?.offline ?? offline;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    setBusy(true);
    logUi("info", `sign in submitted (webdav password typed=${askWebdav})`);
    try {
      await api.signIn({ webdavPassword: askWebdav ? webdav : null });
      logUi("info", "sign in done");
      setWebdav("");
      onSignedIn();
    } catch (err) {
      const cmdErr = toCommandError(err);
      logUi("warn", `sign in failed (code=${cmdErr.code})`);
      setError(errorMessage(cmdErr));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex h-full items-center justify-center overflow-y-auto p-8">
      <form onSubmit={submit} className="flex w-full max-w-[400px] flex-col gap-5" noValidate>
        <Brand />
        <TitleBlock title="Sign in">
          {serverUrl && <span className="text-caption break-all">{displayHost(serverUrl)}</span>}
        </TitleBlock>

        {banner && (
          <div role="alert" className="flex flex-col gap-2 rounded-lg border border-input bg-field p-4">
            <span className="font-medium text-warning">{banner.headline}</span>
            <span className="text-caption text-muted-foreground">{banner.detail}</span>
            <div>
              <Button type="button" variant="outline" size="sm" onClick={() => info.refetch()} disabled={info.isFetching}>
                Try again
              </Button>
            </div>
          </div>
        )}

        {info.isError && <p className="text-caption text-destructive">{errorMessage(info.error)}</p>}

        {askWebdav && (
          <Field id="sign-in-webdav" label="WebDAV password" hint={NO_SIGN_IN_HINT}>
            <Input
              id="sign-in-webdav"
              type="password"
              value={webdav}
              onChange={(e) => setWebdav(e.target.value)}
              autoComplete="current-password"
              autoFocus
            />
          </Field>
        )}
        <FormError message={error} />
        <Button type="submit" size="lg" disabled={busy}>
          Sign in
        </Button>
      </form>
    </div>
  );
}
