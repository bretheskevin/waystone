import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { UserPicker } from "@/features/setup/UserPicker";
import { USER_STEP_HINT, USER_STEP_TITLE } from "@/features/setup/UserStep";
import { useSelection } from "@/features/shell/selection";
import { logUi } from "@/lib/api";
import { resetUserCaches } from "@/lib/queries";
import type { User } from "@/lib/types";

// The server user this install syncs, and the picker to switch to another one.
export function UserSection({ user }: { user: User | null }) {
  const qc = useQueryClient();
  const [open, setOpen] = useState(false);

  const chosen = (next: User) => {
    logUi("info", `settings: switched user to ${next.slug}`);
    // What is on screen belongs to the previous user's space.
    useSelection.getState().setSelected(null);
    resetUserCaches(qc);
    setOpen(false);
    toast.success(`Now syncing ${next.name}'s saves.`);
  };

  return (
    <section className="flex flex-col gap-3">
      <h2 className="text-base font-semibold">User</h2>
      <div className="flex items-center justify-between gap-4">
        <div className="flex min-w-0 flex-col">
          <span className="truncate">{user?.name ?? "No user picked"}</span>
          <span className="text-caption text-muted-foreground">Each person on this server has their own saves.</span>
        </div>
        <Button type="button" variant="outline" aria-label="Change user" onClick={() => setOpen(true)}>
          Change
        </Button>
      </div>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-[440px]">
          <DialogHeader>
            <DialogTitle>{USER_STEP_TITLE}</DialogTitle>
            <DialogDescription>{USER_STEP_HINT}</DialogDescription>
          </DialogHeader>
          {open && <UserPicker current={user} onChosen={chosen} />}
        </DialogContent>
      </Dialog>
    </section>
  );
}
