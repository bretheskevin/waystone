import { Brand } from "@/components/Brand";
import { TitleBlock } from "@/components/TitleBlock";
import { UserPicker } from "./UserPicker";

export const USER_STEP_TITLE = "Who's playing?";
export const USER_STEP_HINT = "Everyone on this server keeps their own saves. Pick yours, or add a new user.";

// The full-page user step: after connecting a server, and for a session without a user.
export function UserStep({ onDone }: { onDone: () => void }) {
  return (
    <div className="flex h-full items-center justify-center overflow-y-auto p-8">
      <div className="flex w-full max-w-[440px] flex-col gap-6">
        <Brand />
        <TitleBlock title={USER_STEP_TITLE}>{USER_STEP_HINT}</TitleBlock>
        <UserPicker onChosen={onDone} />
      </div>
    </div>
  );
}
