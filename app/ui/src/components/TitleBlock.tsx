import type { ReactNode } from "react";

type Props = { title: string; children?: ReactNode };

// A screen's h1 with its muted subtitle.
export function TitleBlock({ title, children }: Props) {
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <h1 className="text-2xl font-semibold">{title}</h1>
      {children && <div className="text-muted-foreground">{children}</div>}
    </div>
  );
}
