import { a } from "./a";

let depth = 0;

export function c(): string {
  depth += 1;
  return depth > 2 ? helper() : a();
}

function helper(): string {
  return "c";
}

function deadHelper(): string {
  return "never called";
}
