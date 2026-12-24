package main

import "fmt"

// Escape analysis moves the local to the heap; the pointer stays valid.
func make_() *string {
	s := "temporary"
	return &s
}

func main() { fmt.Println(*make_()) }
