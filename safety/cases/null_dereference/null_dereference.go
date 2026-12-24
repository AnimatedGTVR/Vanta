package main

import "fmt"

func find(key int) *int {
	if key == 1 {
		ten := 10
		return &ten
	}
	return nil
}

func main() { fmt.Println(*find(2)) }
