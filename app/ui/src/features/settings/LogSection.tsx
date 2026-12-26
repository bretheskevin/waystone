import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";
import { ConfirmDialog } from "@/components/ConfirmDialog";
import { Button } from "@/components/ui/button";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { openFolder } from "@/lib/openFolder";

export function LogSection({ logDir, onLoggedOut }: { logDir: string; onLoggedOut: () => void }) {
  const [confirm, setConfirm] = useState(false);
  const logout = useMutation({
    mutationFn: api.logout,
    onSuccess: () => {
      logUi("info", "logged out");
      onLoggedOut();
    },
    onError: (err) => {
      logUi("error", `logout failed: ${errorMessage(err)}`);
      toast.error(errorMessage(err));
    },
  });

  return (
    <section className="flex flex-col gap-5">
      <h2 className="text-base font-semibold">This PC</h2>
      <div className="flex flex-col gap-2">
        <span className="text-caption text-muted-foreground">Log folder</span>
        <div className="flex items-center gap-3">
          <code className="min-w-0 flex-1 truncate font-mono text-caption">{logDir}</code>
          <Button
            variant="outline"
            size="sm"
            disabled={!logDir}
            onClick={() => openFolder(logDir)}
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
      <ConfirmDialog
        open={confirm}
        title="Log out?"
        description="Waystone forgets the saved session on this PC. You will need your passphrase or recovery key to unlock it again."
        confirmLabel="Log out"
        variant="destructive"
        onConfirm={() => logout.mutate()}
        onCancel={() => setConfirm(false)}
      />
    </section>
  );
}
