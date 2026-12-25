import { formatUser } from "./format";
import { Schema } from "./schema";

export interface User {
  name: string;
}

export function describe(user: User, schema?: Schema): string {
  return formatUser(user) + (schema ? schema.version : "");
}
