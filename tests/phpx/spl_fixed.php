<?php

namespace Cases;

class Grid extends \SplFixedArray
{
    public $name = 'grid';
    protected $guard = 1;
    private $hidden = 2;

    public function offsetGet($index): mixed
    {
        return 'g' . parent::offsetGet($index);
    }
}

class Station implements \SplSubject
{
    private $observers;
    public $state = 0;

    public function __construct()
    {
        $this->observers = new \SplObjectStorage();
    }

    public function attach(\SplObserver $observer): void
    {
        $this->observers->attach($observer);
    }

    public function detach(\SplObserver $observer): void
    {
        $this->observers->detach($observer);
    }

    public function notify(): void
    {
        foreach ($this->observers as $observer) {
            $observer->update($this);
        }
    }

    public function count()
    {
        return count($this->observers);
    }
}

class Listener implements \SplObserver
{
    public $seen = [];

    public function __construct(public $id)
    {
    }

    public function update(\SplSubject $subject): void
    {
        $this->seen[] = $this->id . ':' . $subject->state;
    }
}

class SplFixedArrayBasics extends SplBase
{
    public function run()
    {
        $f = new \SplFixedArray(3);
        $out = [$f->getSize(), $f->count(), $f->toArray(), count($f)];
        $f[0] = 'a';
        $f[1] = 2;
        $f['2'] = [3];
        $out[] = [$f[0], $f[1], $f[2], $f->toArray()];
        $out[] = self::attempt(fn() => $f[3]);
        $out[] = self::attempt(fn() => $f[-1]);
        $out[] = self::attempt(fn() => $f['x']);
        $out[] = self::attempt(fn() => $f['01']);
        $out[] = self::attempt(fn() => $f[null]);
        $out[] = self::attempt(fn() => $f[[]]);
        $out[] = self::attempt(fn() => $f[new Listener(1)]);
        $out[] = self::attempt(function () use ($f) {
            $f[3] = 1;
        });
        $out[] = self::attempt(function () use ($f) {
            $f[] = 1;
        });
        $out[] = [isset($f[0]), isset($f[5]), isset($f[-1]), $f->offsetExists(2), empty($f[0]), $f[true]];
        $f[1] = null;
        $out[] = [isset($f[1]), $f->offsetExists(1), $f->offsetGet(1)];
        unset($f[0]);
        $out[] = $f->toArray();
        $out[] = self::attempt(function () use ($f) {
            unset($f[7]);
        });
        $out[] = $f->setSize(5);
        $out[] = [$f->getSize(), $f->toArray()];
        $out[] = $f->setSize(1);
        $out[] = [$f->getSize(), $f->toArray()];
        $out[] = self::attempt(fn() => $f->setSize(-1));
        $out[] = self::attempt(fn() => new \SplFixedArray(-1));
        $empty = new \SplFixedArray();
        $out[] = [$empty->getSize(), $empty->toArray(), count($empty)];
        $out[] = [$f instanceof \IteratorAggregate, $f instanceof \ArrayAccess, $f instanceof \Countable, $f instanceof \JsonSerializable, $f instanceof \Traversable];
        return $out;
    }
}

class SplFixedArrayConversion extends SplBase
{
    public function run()
    {
        $out = [];
        $out[] = \SplFixedArray::fromArray([1, 2, 3])->toArray();
        $out[] = \SplFixedArray::fromArray([3 => 'x', 1 => 'y'])->toArray();
        $out[] = \SplFixedArray::fromArray([3 => 'x', 1 => 'y'], false)->toArray();
        $out[] = \SplFixedArray::fromArray([])->getSize();
        $out[] = \SplFixedArray::fromArray([5 => 1])->getSize();
        $out[] = self::attempt(fn() => \SplFixedArray::fromArray(['a' => 1]));
        $out[] = self::attempt(fn() => \SplFixedArray::fromArray([-3 => 1]));
        $out[] = \SplFixedArray::fromArray(['a' => 1, 'b' => 2], false)->toArray();
        $out[] = get_class(\SplFixedArray::fromArray([1]));
        $out[] = get_class(Grid::fromArray([1]));
        $f = \SplFixedArray::fromArray([1, null, 'three']);
        $out[] = $f->jsonSerialize();
        $out[] = array_sum(\SplFixedArray::fromArray([1, 2, 3])->toArray());
        return $out;
    }
}

class SplFixedArrayIteration extends SplBase
{
    public function run()
    {
        $f = \SplFixedArray::fromArray(['a', 'b', 'c']);
        $out = [self::drain($f)];
        $it = $f->getIterator();
        $out[] = [get_class($it), $it instanceof \Iterator, $it->valid(), $it->key(), $it->current()];
        $it->next();
        $out[] = [$it->valid(), $it->key(), $it->current()];
        $it->next();
        $it->next();
        $out[] = [$it->valid(), $it->key()];
        $it->rewind();
        $out[] = [$it->valid(), $it->key(), $it->current()];
        $grow = [];
        foreach ($f as $k => $v) {
            $grow[] = [$k, $v];
            if ($k === 0) {
                $f->setSize(5);
                $f[4] = 'e';
            }
        }
        $out[] = $grow;
        $nested = [];
        foreach (\SplFixedArray::fromArray([1, 2]) as $x) {
            foreach (\SplFixedArray::fromArray([10, 20]) as $y) {
                $nested[] = $x * $y;
            }
        }
        $out[] = $nested;
        $out[] = iterator_to_array(\SplFixedArray::fromArray([7, 8]));
        return $out;
    }
}

class SplFixedArraySubclass extends SplBase
{
    public function run()
    {
        $g = new Grid(2);
        $g[0] = 'x';
        $g[1] = 'y';
        $out = [$g[0], $g[1], $g->offsetGet(0), $g->toArray(), $g->name];
        $rows = [];
        foreach ($g as $k => $v) {
            $rows[] = [$k, $v];
        }
        $out[] = $rows;
        $out[] = serialize($g);
        $back = unserialize(serialize($g));
        $out[] = [get_class($back), $back->getSize(), $back->toArray(), $back->name];
        $copy = clone $g;
        $copy[0] = 'changed';
        $copy->name = 'copy';
        $out[] = [$g->toArray(), $copy->toArray(), $g->name, $copy->name];
        $plain = \SplFixedArray::fromArray([1, 'a', [2]]);
        $out[] = serialize($plain);
        $out[] = $plain->__serialize();
        $out[] = unserialize(serialize($plain))->toArray();
        $fresh = new \SplFixedArray();
        $fresh->__unserialize([5, 6]);
        $out[] = [$fresh->toArray(), $fresh->getSize()];
        return $out;
    }
}

class SplObserverPattern extends SplBase
{
    public function run()
    {
        $station = new Station();
        $a = new Listener('a');
        $b = new Listener('b');
        $station->attach($a);
        $station->attach($b);
        $station->attach($a);
        $station->state = 1;
        $station->notify();
        $station->detach($a);
        $station->state = 2;
        $station->notify();
        return [
            $a->seen,
            $b->seen,
            $station->count(),
            $station instanceof \SplSubject,
            $a instanceof \SplObserver,
            interface_exists('SplSubject'),
            interface_exists('SplObserver'),
            class_exists('SplObjectStorage'),
            class_exists('SplFixedArray'),
            class_exists('SplMinHeap'),
        ];
    }
}
