// Imports User without `import type` but uses it only as a type: TypeScript drops this import.
import { User } from "./model";

export interface Schema {
  version: string;
  owner: User;
}
