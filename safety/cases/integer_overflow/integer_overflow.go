package main

import "fmt"

func main() {
	var x int32 = 2147483600
	for i := 0; i < 100; i++ {
		x += 1
	}
	fmt.Println(x)
}
