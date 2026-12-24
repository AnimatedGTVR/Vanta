package main

import "fmt"

// Go has a garbage collector: memory cannot be freed while it is reachable.
func main() {
	s := "hello"
	t := s
	s = ""
	fmt.Println(t)
}
