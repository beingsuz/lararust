<?php

namespace Cases;

class Ledger extends \SplDoublyLinkedList
{
    public $title = 'ledger';
    private $audit = 3;

    public function push($value): void
    {
        parent::push($value * 2);
    }
}

class Jobs extends \SplQueue
{
    public $name = 'jobs';
}

class Frames extends \SplStack
{
    public static function make()
    {
        return new static();
    }
}

class SplListBasics extends SplBase
{
    public function run()
    {
        $l = new \SplDoublyLinkedList();
        $out = [];
        $out[] = [$l->count(), $l->isEmpty(), $l->getIteratorMode()];
        $out[] = self::attempt(fn() => $l->pop());
        $out[] = self::attempt(fn() => $l->shift());
        $out[] = self::attempt(fn() => $l->top());
        $out[] = self::attempt(fn() => $l->bottom());
        $out[] = self::attempt(fn() => $l->offsetGet(0));
        $out[] = self::attempt(fn() => $l->offsetSet(0, 1));
        $out[] = self::attempt(fn() => $l->offsetUnset(0));
        $out[] = self::attempt(fn() => $l->add(1, 1));
        $out[] = self::attempt(fn() => $l->add(-1, 1));
        $l->push('b');
        $l->push('c');
        $l->unshift('a');
        $l->add(3, 'd');
        $l->add(1, 'x');
        $out[] = [$l->count(), $l->isEmpty(), $l->top(), $l->bottom()];
        $out[] = self::drain($l);
        $out[] = [$l[0], $l[1], $l[4], $l['2'], isset($l[5]), isset($l[4]), isset($l[-1]), $l->offsetExists(0)];
        $l[1] = 'y';
        $l[] = 'e';
        $out[] = self::drain($l);
        unset($l[0]);
        $out[] = self::drain($l);
        $out[] = self::attempt(fn() => $l[9]);
        $out[] = self::attempt(fn() => $l[-1]);
        $out[] = self::attempt(fn() => $l['x']);
        $out[] = self::attempt(fn() => $l->offsetSet(9, 1));
        $out[] = self::attempt(fn() => $l->offsetUnset(9));
        $out[] = [$l->pop(), $l->shift(), $l->count()];
        $out[] = $l->setIteratorMode(\SplDoublyLinkedList::IT_MODE_LIFO);
        $out[] = self::drain($l);
        $out[] = $l->setIteratorMode(5);
        $out[] = $l->getIteratorMode();
        $out[] = [$l[0], $l[1]];
        $l->setIteratorMode(\SplDoublyLinkedList::IT_MODE_LIFO);
        $l->add(1, 'ins');
        $out[] = self::drain($l);
        $out[] = [\SplDoublyLinkedList::IT_MODE_LIFO, \SplDoublyLinkedList::IT_MODE_FIFO, \SplDoublyLinkedList::IT_MODE_DELETE, \SplDoublyLinkedList::IT_MODE_KEEP];
        $out[] = [$l instanceof \Iterator, $l instanceof \Countable, $l instanceof \ArrayAccess, $l instanceof \Serializable];
        return $out;
    }
}

class SplListIteration extends SplBase
{
    public function run()
    {
        $l = new \SplDoublyLinkedList();
        foreach ([1, 2, 3, 4] as $n) {
            $l->push($n);
        }
        $out = [];
        $l->rewind();
        $steps = [];
        while ($l->valid()) {
            $steps[] = [$l->key(), $l->current()];
            $l->next();
        }
        $steps[] = [$l->key(), $l->current(), $l->valid()];
        $out[] = $steps;
        $l->rewind();
        $l->next();
        $l->next();
        $trace = [[$l->key(), $l->current()]];
        $l->prev();
        $trace[] = [$l->key(), $l->current()];
        $l->prev();
        $l->prev();
        $trace[] = [$l->key(), $l->current(), $l->valid()];
        $out[] = $trace;
        $l->setIteratorMode(\SplDoublyLinkedList::IT_MODE_LIFO);
        $l->rewind();
        $trace = [[$l->key(), $l->current()]];
        $l->next();
        $trace[] = [$l->key(), $l->current()];
        $l->prev();
        $l->prev();
        $trace[] = [$l->key(), $l->current(), $l->valid()];
        $out[] = $trace;
        $l->setIteratorMode(\SplDoublyLinkedList::IT_MODE_FIFO | \SplDoublyLinkedList::IT_MODE_DELETE);
        $out[] = self::drain($l);
        $out[] = $l->count();
        foreach ([5, 6, 7] as $n) {
            $l->push($n);
        }
        $l->setIteratorMode(\SplDoublyLinkedList::IT_MODE_LIFO | \SplDoublyLinkedList::IT_MODE_DELETE);
        $out[] = self::drain($l);
        $out[] = $l->count();
        $l->setIteratorMode(\SplDoublyLinkedList::IT_MODE_FIFO | \SplDoublyLinkedList::IT_MODE_KEEP);
        $l->push('p');
        $l->push('q');
        $out[] = self::drain($l);
        $out[] = self::drain($l);
        return $out;
    }
}

class SplQueueStackCases extends SplBase
{
    public function run()
    {
        $q = new \SplQueue();
        $s = new \SplStack();
        $out = [$q->getIteratorMode(), $s->getIteratorMode()];
        $out[] = self::attempt(fn() => $q->dequeue());
        $out[] = self::attempt(fn() => $s->pop());
        foreach ([1, 2, 3] as $n) {
            $q->enqueue($n);
            $s->push($n);
        }
        $q[] = 4;
        $s[] = 4;
        $out[] = self::drain($q);
        $out[] = self::drain($s);
        $out[] = [$q[0], $q[3], $s[0], $s[3]];
        $out[] = [$q->top(), $q->bottom(), $s->top(), $s->bottom()];
        $out[] = [$q->dequeue(), $s->pop(), $q->count(), $s->count()];
        $out[] = self::attempt(fn() => $s->setIteratorMode(\SplDoublyLinkedList::IT_MODE_FIFO));
        $out[] = self::attempt(fn() => $q->setIteratorMode(\SplDoublyLinkedList::IT_MODE_LIFO));
        $out[] = self::attempt(fn() => $q->setIteratorMode(\SplDoublyLinkedList::IT_MODE_DELETE));
        $out[] = self::attempt(fn() => $s->setIteratorMode(\SplDoublyLinkedList::IT_MODE_LIFO | \SplDoublyLinkedList::IT_MODE_DELETE));
        $out[] = [$q->getIteratorMode(), $s->getIteratorMode()];
        $out[] = self::drain($q);
        $out[] = self::drain($s);
        $out[] = [$q->count(), $s->count()];
        $q->add(0, 'front');
        $out[] = self::drain($q);
        $out[] = [$q instanceof \SplDoublyLinkedList, $s instanceof \SplDoublyLinkedList];
        return $out;
    }
}

class SplListSubclasses extends SplBase
{
    public function run()
    {
        $l = new Ledger();
        $l->push(2);
        $l->push(5);
        $l[] = 7;
        $l->unshift(1);
        $out = [self::drain($l), $l->title];
        $j = new Jobs();
        $j->enqueue('a');
        $j->enqueue('b');
        $out[] = [$j->name, $j->dequeue(), $j->count(), $j->getIteratorMode()];
        $f = Frames::make();
        $f->push('x');
        $f->push('y');
        $out[] = [get_class($f), $f->top(), $f->pop(), $f->count(), $f->getIteratorMode()];
        $copy = clone $f;
        $copy->push('z');
        $out[] = [$f->count(), $copy->count()];
        $out[] = [count($l), count($j), count($f)];
        return $out;
    }
}

class SplListSerialization extends SplBase
{
    public function run()
    {
        $l = new \SplDoublyLinkedList();
        $q = new \SplQueue();
        $s = new \SplStack();
        foreach ([1, 'two', [3]] as $v) {
            $l->push($v);
            $q->push($v);
            $s->push($v);
        }
        $out = [serialize($l), serialize($q), serialize($s)];
        $out[] = $l->__serialize();
        $out[] = $l->serialize();
        $out[] = $s->serialize();
        $back = unserialize(serialize($s));
        $out[] = [get_class($back), $back->getIteratorMode(), self::drain($back), $back->count()];
        $back = unserialize(serialize($q));
        $out[] = [get_class($back), $back->getIteratorMode(), self::drain($back)];
        $back = unserialize(serialize($l));
        $out[] = [get_class($back), $back->getIteratorMode(), $back[2]];
        $ledger = new Ledger();
        $ledger->title = 'saved';
        $ledger->push(4);
        $out[] = serialize($ledger);
        $back = unserialize(serialize($ledger));
        $out[] = [get_class($back), $back->title, self::drain($back)];
        $fresh = new \SplDoublyLinkedList();
        $out[] = self::attempt(fn() => $fresh->__unserialize([1]));
        $out[] = self::attempt(fn() => $fresh->__unserialize(['x', [], []]));
        $out[] = self::attempt(fn() => $fresh->__unserialize([2, [1, 2], []]));
        $out[] = [$fresh->getIteratorMode(), self::drain($fresh)];
        return $out;
    }
}
