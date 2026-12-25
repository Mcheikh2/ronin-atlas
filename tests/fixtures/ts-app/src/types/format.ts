import type { User } from "./model";

export function formatUser(user: User): string {
  return `user ${user.name}`;
}
