import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Field } from "@/components/Field";
import { FormError } from "@/components/FormError";
import { OptionSelect } from "@/components/OptionSelect";
import { SwitchField } from "@/components/SwitchField";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api, logUi } from "@/lib/api";
import { NO_SIGN_IN_HINT } from "@/lib/hints";
import { reportRejection } from "@/lib/notify";
import { keys } from "@/lib/queries";
import type { Settings, SettingsEffect } from "@/lib/types";

const EFFECT_TOAST: Record<Exclude<SettingsEffect, "clearSession">, string> = {
  none: "Settings saved.",
  rebuildCreds: "Settings saved. The new WebDAV password is in use.",
  passwordNotApplied: "Settings saved, but the WebDAV password was not changed. Sign in first, then set it again.",
};

export function SettingsForm({ settings, onSessionCleared }: { settings: Settings; onSessionCleared: () => void }) {
  const qc = useQueryClient();
  const id = useId();
  const [serverUrl, setServerUrl] = useState(settings.serverUrl);
  const [username, setUsername] = useState(settings.username ?? "");
  const [password, setPassword] = useState("");
  const [policy, setPolicy] = useState(settings.conflictPolicy);
  const [safety, setSafety] = useState(settings.safetyBackup);
  const [autoSync, setAutoSync] = useState(settings.autoSync);
  const [startAtLogin, setStartAtLogin] = useState(settings.startAtLogin);
  const [invalid, setInvalid] = useState<string | null>(null);

  const save = useMutation({
    mutationFn: () =>
      api.saveSettings({
        serverUrl: serverUrl.trim(),
        username: username.trim() || null,
        webdavPassword: password || null,
        conflictPolicy: policy,
        safetyBackup: safety,
        autoSync,
        startAtLogin,
      }),
    onSuccess: ({ effect }) => {
      logUi("info", `settings saved (effect=${effect})`);
      setPassword("");
      qc.invalidateQueries({ queryKey: keys.settings });
      qc.invalidateQueries({ queryKey: keys.appInfo });
      if (effect === "clearSession") {
        toast.info("Your server or sign-in changed. Sign in again to continue.");
        onSessionCleared();
      } else if (effect === "passwordNotApplied") {
        toast.warning(EFFECT_TOAST[effect]);
      } else {
        toast.success(EFFECT_TOAST[effect]);
      }
    },
    onError: (err) => reportRejection("settings save failed", err, setInvalid),
  });

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setInvalid(null);
    save.mutate();
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-5">
      <h2 className="text-base font-semibold">Server</h2>
      <Field id={`${id}-url`} label="Server URL">
        <Input
          id={`${id}-url`}
          value={serverUrl}
          onChange={(e) => setServerUrl(e.target.value)}
          className="font-mono text-caption"
          spellCheck={false}
        />
      </Field>
      <Field id={`${id}-user`} label="WebDAV username" hint={NO_SIGN_IN_HINT}>
        <Input id={`${id}-user`} value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="off" />
      </Field>
      <Field id={`${id}-pass`} label="New WebDAV password">
        <Input
          id={`${id}-pass`}
          type="password"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          placeholder="Leave empty to keep the current one"
          autoComplete="new-password"
        />
      </Field>
      <h2 className="mt-2 text-base font-semibold">Syncing</h2>
      <Field id={`${id}-policy`} label="When both sides changed a save">
        <OptionSelect
          id={`${id}-policy`}
          value={policy}
          onChange={setPolicy}
          options={settings.conflictPolicies.map((p) => ({ value: p.id, label: p.label }))}
          className="w-[280px]"
        />
      </Field>
      <SwitchField
        id={`${id}-auto`}
        label="Sync automatically"
        hint="Uploads a save a few seconds after a game writes it, and syncs everything when Waystone starts. With this on, closing the window keeps Waystone running in the tray."
        checked={autoSync}
        onCheckedChange={setAutoSync}
      />
      <SwitchField
        id={`${id}-login`}
        label="Start at login"
        hint="Waystone starts hidden in the tray when you log in to this computer."
        checked={startAtLogin}
        onCheckedChange={setStartAtLogin}
      />
      <SwitchField
        id={`${id}-safety`}
        label="Keep a snapshot before replacing a save"
        hint="Snapshots stay on this PC and can be restored later."
        checked={safety}
        onCheckedChange={setSafety}
      />
      <FormError message={invalid} />
      <div>
        <Button type="submit" disabled={save.isPending}>
          Save changes
        </Button>
      </div>
    </form>
  );
}
