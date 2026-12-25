package main

import (
	"fmt"

	"example.com/fx/internal/store"
)

func main() {
	s := store.New()
	fmt.Println(s.Count())
}
