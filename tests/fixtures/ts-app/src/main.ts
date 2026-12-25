import { App } from "@/app";
import { a } from "@/cycle/a";
import { describe } from "@/types/model";
import { missing } from "./missing";

export function start(): string {
  return App() + a() + describe({ name: "x" }) + missing;
}

start();
