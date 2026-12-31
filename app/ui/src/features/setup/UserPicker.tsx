import { useMutation, useQuery } from "@tanstack/react-query";
import { useId, useState, type FormEvent } from "react";
import { Field } from "@/components/Field";
import { FormError } from "@/components/FormError";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import { keys } from "@/lib/queries";
import type { User } from "@/lib/types";

async function listUsers(): Promise<User[]> {
  try {
    const users = await api.listUsers();
    logUi("info", `user picker: ${users.length} user(s) on the server`);
    return users;
  } catch (err) {
    logUi("warn", `user picker: listing users failed: ${errorMessage(err)}`);
    throw err;
  }
}

type Props = {
  // The user this install syncs now, if any.
  current?: User | null;
  onChosen: (user: User) => void;
};

// Picks the server user (save space) this install syncs: an existing one, or a new name.
export function UserPicker({ current, onChosen }: Props) {
  const id = useId();
  // Each visit lists again: another device may have added a user.
  const users = useQuery({ queryKey: keys.users, queryFn: listUsers, staleTime: 0 });
  const [picked, setPicked] = useState<string | null>(null);
  const [newName, setNewName] = useState("");
  const [error, setError] = useState<string | null>(null);

  const choose = useMutation({
    mutationFn: (name: string) => api.chooseUser(name),
    onSuccess: (user) => {
      logUi("info", `user chosen: ${user.slug}`);
      onChosen(user);
    },
    onError: (err) => {
      const cmdErr = toCommandError(err);
      logUi("warn", `choosing a user failed (code=${cmdErr.code})`);
      setError(errorMessage(cmdErr));
    },
  });

  const typed = newName.trim();
  const pickedUser = users.data?.find((u) => u.slug === picked);
  const name = typed || pickedUser?.name || "";

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!name) return;
    setError(null);
    logUi("info", `user picker: submitted (${typed ? "new" : "existing"})`);
    choose.mutate(name);
  };

  const typeName = (value: string) => {
    setNewName(value);
    if (value.trim()) setPicked(null);
  };

  const pick = (slug: string) => {
    setPicked(slug);
    setNewName("");
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-5" noValidate>
      {users.isPending && <p className="text-caption text-muted-foreground">Looking for users on the server…</p>}
      {users.isError && (
        <p className="text-caption text-destructive">Listing the users failed. {errorMessage(users.error)}</p>
      )}
      {!!users.data?.length && (
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-2 text-sm font-medium">Users on this server</legend>
          {users.data.map((u) => (
            <label key={u.slug} className="flex items-center gap-3 rounded-md border px-3 py-2">
              <input
                type="radio"
                name={`${id}-user`}
                value={u.slug}
                checked={picked === u.slug}
                onChange={() => pick(u.slug)}
              />
              <span>{u.name}</span>
              {current?.slug === u.slug && <span className="ml-auto text-caption text-muted-foreground">current</span>}
            </label>
          ))}
        </fieldset>
      )}
      <Field id={`${id}-new`} label="New user" hint="Saves made under a new name start empty on the server.">
        <Input id={`${id}-new`} value={newName} onChange={(e) => typeName(e.target.value)} autoComplete="off" />
      </Field>
      <FormError message={error} />
      <Button type="submit" size="lg" disabled={!name || choose.isPending}>
        Continue
      </Button>
    </form>
  );
}
