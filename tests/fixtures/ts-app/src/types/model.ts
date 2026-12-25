import { formatUser } from "./format";

export interface User {
  name: string;
}

export function describe(user: User): string {
  return formatUser(user);
}
