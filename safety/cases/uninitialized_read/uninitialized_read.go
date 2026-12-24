package main

import "fmt"

// Every Go variable starts at its zero value.
func main() {
	var x int
	if false {
		x = 1
	}
	fmt.Println(x)
}
