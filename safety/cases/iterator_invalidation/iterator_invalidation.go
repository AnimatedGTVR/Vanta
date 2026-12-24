package main

import "fmt"

// Ranging over a slice evaluates it once; appends go to a new backing array.
func main() {
	v := []int{1, 2, 3}
	for _, x := range v {
		v = append(v, x)
	}
	fmt.Println(len(v))
}
