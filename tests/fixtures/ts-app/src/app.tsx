import React from "react";
import { Button } from "@/ui";
import "./styles.css";

export function App(): string {
  void import("./lazy");
  return String(<Button label="go" />);
}
