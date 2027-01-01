import { Separator } from "@/components/ui/separator";
import { errorMessage } from "@/lib/errors";
import { useAppInfo, useSettings } from "@/lib/queries";
import { LogSection } from "./LogSection";
import { SettingsForm } from "./SettingsForm";
import { UpdateSection } from "./UpdateSection";
import { UserSection } from "./UserSection";

type Props = { onSessionCleared: () => void };

export function SettingsScreen({ onSessionCleared }: Props) {
  const settings = useSettings();
  const info = useAppInfo();

  return (
    <div className="h-full overflow-y-auto">
      <div className="flex max-w-[560px] flex-col gap-8 px-6 pt-5 pb-10">
        <h1 className="text-2xl font-semibold">Settings</h1>
        <UserSection user={info.data?.user ?? null} />
        <Separator />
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
