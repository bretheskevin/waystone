import { BrandedPage } from "@/components/BrandedPage";
import { TitleBlock } from "@/components/TitleBlock";
import { UserPicker } from "./UserPicker";

export const USER_STEP_TITLE = "Who's playing?";
export const USER_STEP_HINT = "Everyone on this server keeps their own saves. Pick yours, or add a new user.";

// The full-page user step: after connecting a server, and for a session without a user.
export function UserStep({ onDone }: { onDone: () => void }) {
  return (
    <BrandedPage>
      <TitleBlock title={USER_STEP_TITLE}>{USER_STEP_HINT}</TitleBlock>
      <UserPicker onChosen={onDone} />
    </BrandedPage>
  );
}
