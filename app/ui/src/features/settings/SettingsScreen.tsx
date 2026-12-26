import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId, useState, type FormEvent } from "react";
import { toast } from "sonner";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { Switch } from "@/components/ui/switch";
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import { keys, useAppInfo, useSettings } from "@/lib/queries";
import type { Settings, SettingsEffect } from "@/lib/types";
import { UpdateSection } from "./UpdateSection";

type Props = { onSessionCleared: () => void };

const EFFECT_TOAST: Record<Exclude<SettingsEffect, "clearSession">, string> = {
  none: "Settings saved.",
  rebuildCreds: "Settings saved. The new WebDAV password is in use.",
  passwordNotApplied: "Settings saved, but the WebDAV password was not changed. Unlock first, then set it again.",
};

export function SettingsScreen({ onSessionCleared }: Props) {
  const settings = useSettings();
  const info = useAppInfo();

  return (
    <div className="h-full overflow-y-auto">
      <div className="flex max-w-[560px] flex-col gap-8 px-7 pt-5 pb-10">
        <h1 className="text-2xl font-semibold">Settings</h1>
        {settings.data ? (
          <SettingsForm settings={settings.data} onSessionCleared={onSessionCleared} />
        ) : (
          <p className={settings.isError ? "text-destructive" : "text-muted-foreground"}>
            {settings.isError ? errorMessage(settings.error) : "Loading settings"}
          </p>
        )}
        <Separator />
        <UpdateSection version={info.data?.version ?? ""} />
        <Separator />
        <LogSection logDir={info.data?.logDir ?? ""} onLoggedOut={onSessionCleared} />
      </div>
    </div>
  );
}

function SettingsForm({ settings, onSessionCleared }: { settings: Settings; onSessionCleared: () => void }) {
  const qc = useQueryClient();
  const id = useId();
  const [serverUrl, setServerUrl] = useState(settings.serverUrl);
  const [username, setUsername] = useState(settings.username ?? "");
  const [password, setPassword] = useState("");
  const [policy, setPolicy] = useState(settings.conflictPolicy);
  const [safety, setSafety] = useState(settings.safetyBackup);
  const [invalid, setInvalid] = useState<string | null>(null);

  const save = useMutation({
    mutationFn: () =>
      api.saveSettings({
        serverUrl: serverUrl.trim(),
        username: username.trim() || null,
        webdavPassword: password || null,
        conflictPolicy: policy,
        safetyBackup: safety,
      }),
    onSuccess: ({ effect }) => {
      logUi("info", `settings saved (effect=${effect})`);
      setPassword("");
      qc.invalidateQueries({ queryKey: keys.settings });
      qc.invalidateQueries({ queryKey: keys.appInfo });
      if (effect === "clearSession") {
        toast.info("The server changed. Unlock again to continue.");
        onSessionCleared();
      } else if (effect === "passwordNotApplied") {
        toast.warning(EFFECT_TOAST[effect]);
      } else {
        toast.success(EFFECT_TOAST[effect]);
      }
    },
    onError: (err) => {
      const e = toCommandError(err);
      logUi("warn", `settings save failed (code=${e.code}): ${e.message}`);
      if (e.code === "invalid") setInvalid(errorMessage(e));
      else toast.error(errorMessage(e));
    },
  });

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setInvalid(null);
    save.mutate();
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-5">
      <h2 className="text-base font-semibold">Server</h2>
      <div className="flex flex-col gap-2">
        <Label htmlFor={`${id}-url`}>Server URL</Label>
        <Input
          id={`${id}-url`}
          value={serverUrl}
          onChange={(e) => setServerUrl(e.target.value)}
          className="font-mono text-[13px]"
          spellCheck={false}
        />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor={`${id}-user`}>WebDAV username</Label>
        <Input id={`${id}-user`} value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="off" />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor={`${id}-pass`}>New WebDAV password</Label>
        <Input
          id={`${id}-pass`}
          type="password"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          placeholder="Leave empty to keep the current one"
          autoComplete="new-password"
        />
      </div>
      <h2 className="mt-2 text-base font-semibold">Syncing</h2>
      <div className="flex flex-col gap-2">
        <Label htmlFor={`${id}-policy`}>When both sides changed a save</Label>
        <Select value={policy} onValueChange={setPolicy}>
          <SelectTrigger id={`${id}-policy`} className="w-[280px]">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {settings.conflictPolicies.map((p) => (
              <SelectItem key={p.id} value={p.id}>
                {p.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      <div className="flex items-start gap-3">
        <Switch id={`${id}-safety`} checked={safety} onCheckedChange={setSafety} className="mt-0.5" />
        <div className="flex flex-col gap-1">
          <Label htmlFor={`${id}-safety`}>Keep a snapshot before replacing a save</Label>
          <span className="text-[13px] text-muted-foreground">Snapshots stay on this PC and can be restored later.</span>
        </div>
      </div>
      {invalid && (
        <p role="alert" className="text-[13px] text-destructive">
          {invalid}
        </p>
      )}
      <div>
        <Button type="submit" disabled={save.isPending}>
          Save changes
        </Button>
      </div>
    </form>
  );
}

function LogSection({ logDir, onLoggedOut }: { logDir: string; onLoggedOut: () => void }) {
  const [confirm, setConfirm] = useState(false);
  const logout = useMutation({
    mutationFn: api.logout,
    onSuccess: () => {
      logUi("info", "logged out");
      onLoggedOut();
    },
    onError: (err) => toast.error(errorMessage(err)),
  });

  return (
    <section className="flex flex-col gap-5">
      <h2 className="text-base font-semibold">This PC</h2>
      <div className="flex flex-col gap-2">
        <span className="text-[13px] text-muted-foreground">Log folder</span>
        <div className="flex items-center gap-3">
          <code className="min-w-0 flex-1 truncate font-mono text-[13px]">{logDir}</code>
          <Button
            variant="outline"
            size="sm"
            disabled={!logDir}
            onClick={() => api.openPath(logDir).catch((err) => toast.error(errorMessage(err)))}
          >
            Open log folder
          </Button>
        </div>
      </div>
      <div>
        <Button variant="outline" onClick={() => setConfirm(true)}>
          Log out
        </Button>
      </div>
      <AlertDialog open={confirm} onOpenChange={setConfirm}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Log out?</AlertDialogTitle>
            <AlertDialogDescription>
              Waystone forgets the saved session on this PC. You will need your passphrase or recovery key to unlock
              it again.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <AlertDialogAction variant="destructive" onClick={() => logout.mutate()}>
              Log out
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </section>
  );
}
