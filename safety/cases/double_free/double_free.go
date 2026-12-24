package main

// Go has no explicit free; the collector reclaims memory once.
func main() {
	s := make([]byte, 16)
	s = nil
	_ = s
}
