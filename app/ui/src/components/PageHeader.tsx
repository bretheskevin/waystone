import type { ReactNode } from "react";
import { TitleBlock } from "@/components/TitleBlock";

type Props = { title: string; description?: string; children?: ReactNode };

// Top of a main-area screen: the title, then the screen's own controls on the same row.
export function PageHeader({ title, description, children }: Props) {
  return (
    <header className="flex items-center gap-4 px-7 pt-5 pb-4">
      <TitleBlock title={title}>{description}</TitleBlock>
      {children}
    </header>
  );
}
