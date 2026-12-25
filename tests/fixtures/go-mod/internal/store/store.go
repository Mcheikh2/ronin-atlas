package store

// Store keeps items in memory.
type Store struct {
	items []string
}

// New returns a store with seed data.
func New() *Store {
	return &Store{items: seed()}
}

// Count reports how many items are stored.
func (s *Store) Count() int {
	if s == nil {
		return 0
	}
	return len(s.items)
}
