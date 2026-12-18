<?php

namespace Cases;

class Tagged extends \SplObjectStorage
{
    public $label = 'tagged';
    protected $secret = 7;

    public function getHash($object): string
    {
        return $object->group;
    }
}

class Token
{
    public function __construct(public $name = '', public $group = '')
    {
    }
}

class SplObjectStorageBasics extends SplBase
{
    public function run()
    {
        $a = new Token('a');
        $b = new Token('b');
        $c = new Token('c');
        $s = new \SplObjectStorage();
        $out = [];
        $out[] = $s->count();
        $s->attach($a);
        $s->attach($b, ['info' => 1]);
        $s[$c] = 'three';
        $out[] = $s->count();
        $out[] = $s->contains($a);
        $out[] = $s->contains(new Token('z'));
        $out[] = isset($s[$b]);
        $out[] = $s[$b];
        $out[] = $s[$c];
        $out[] = $s[$a];
        $s->attach($a, 'again');
        $out[] = $s[$a];
        $out[] = $s->count();
        $s->detach($b);
        $out[] = $s->count();
        $out[] = $s->contains($b);
        unset($s[$c]);
        $out[] = $s->count();
        $s->detach($b);
        $out[] = $s->count();
        $out[] = self::attempt(fn() => $s[$b]);
        $out[] = self::attempt(fn() => $s->attach('x'));
        $out[] = self::attempt(fn() => $s->contains(1));
        $out[] = self::attempt(fn() => $s->detach(null));
        $out[] = self::attempt(fn() => isset($s['k']));
        $out[] = $s->getHash($a) === spl_object_hash($a);
        $out[] = strlen($s->getHash($a));
        $out[] = count($s);
        $out[] = $s->count(COUNT_RECURSIVE);
        return $out;
    }
}

class SplObjectStorageIteration extends SplBase
{
    public function run()
    {
        $objects = [new Token('a'), new Token('b'), new Token('c'), new Token('d')];
        $s = new \SplObjectStorage();
        foreach ($objects as $i => $o) {
            $s->attach($o, $i * 10);
        }
        $out = [];
        $s->rewind();
        while ($s->valid()) {
            $out[] = [$s->key(), $s->current()->name, $s->getInfo()];
            $s->setInfo($s->getInfo() + 1);
            $s->next();
        }
        $out[] = $s->valid();
        $out[] = $s->key();
        $out[] = self::attempt(fn() => $s->current());
        $out[] = $s->getInfo();
        $rows = [];
        foreach ($s as $index => $obj) {
            $rows[] = [$index, $obj->name, $s[$obj]];
        }
        $out[] = $rows;
        $out[] = self::attempt(function () use ($s) {
            $s->seek(2);
            return [$s->key(), $s->current()->name];
        });
        $out[] = self::attempt(fn() => $s->seek(4));
        $out[] = self::attempt(fn() => $s->seek(-1));
        $s->rewind();
        $s->setInfo('first');
        $out[] = $s[$objects[0]];
        $empty = new \SplObjectStorage();
        $empty->setInfo('x');
        $out[] = $empty->getInfo();
        $out[] = $empty->valid();
        $out[] = self::attempt(fn() => $empty->current());
        $out[] = self::attempt(fn() => $empty->seek(0));
        $seen = [];
        foreach ($s as $obj) {
            $seen[] = $obj->name;
            if ($obj->name === 'b') {
                $s->detach($obj);
            }
        }
        $out[] = $seen;
        $out[] = $s->count();
        $s->rewind();
        $names = [];
        while ($s->valid()) {
            $names[] = $s->current()->name;
            $s->detach($s->current());
        }
        $out[] = $names;
        $out[] = $s->count();
        return $out;
    }
}

class SplObjectStorageSets extends SplBase
{
    public function run()
    {
        $t = [];
        foreach (['a', 'b', 'c', 'd', 'e'] as $name) {
            $t[$name] = new Token($name);
        }
        $one = new \SplObjectStorage();
        $two = new \SplObjectStorage();
        foreach (['a', 'b', 'c'] as $k) {
            $one->attach($t[$k], $k);
        }
        foreach (['b', 'c', 'd', 'e'] as $k) {
            $two->attach($t[$k], strtoupper($k));
        }
        $names = function ($storage) {
            $o = [];
            foreach ($storage as $obj) {
                $o[] = $obj->name . '=' . $storage[$obj];
            }
            return $o;
        };
        $out = [];
        $copy = clone $one;
        $out[] = $copy->addAll($two);
        $out[] = $names($copy);
        $out[] = $names($one);
        $copy = clone $one;
        $out[] = $copy->removeAll($two);
        $out[] = $names($copy);
        $copy = clone $one;
        $out[] = $copy->removeAllExcept($two);
        $out[] = $names($copy);
        $copy = clone $two;
        $out[] = $copy->removeAllExcept($one);
        $out[] = $names($copy);
        $out[] = $names($two);
        $out[] = self::attempt(fn() => $one->addAll('x'));
        $out[] = self::attempt(fn() => $one->removeAll(new \ArrayObject()));
        $out[] = $one->addAll(new \SplObjectStorage());
        $out[] = $one instanceof \Countable;
        $out[] = $one instanceof \Iterator;
        $out[] = $one instanceof \SeekableIterator;
        $out[] = $one instanceof \ArrayAccess;
        $out[] = $one instanceof \Serializable;
        return $out;
    }
}

class SplObjectStorageSubclass extends SplBase
{
    public function run()
    {
        $s = new Tagged();
        $x = new Token('x', 'g1');
        $y = new Token('y', 'g1');
        $z = new Token('z', 'g2');
        $s->attach($x, 'first');
        $s->attach($y, 'second');
        $s->attach($z, 'third');
        $out = [];
        $out[] = $s->count();
        $out[] = $s->contains(new Token('q', 'g1'));
        $out[] = $s[new Token('q', 'g2')];
        $out[] = $s->getHash($x);
        $names = [];
        foreach ($s as $o) {
            $names[] = $o->name . ':' . $s->getInfo();
        }
        $out[] = $names;
        $s->detach(new Token('r', 'g1'));
        $out[] = $s->count();
        $out[] = $s->label;
        $copy = clone $s;
        $copy->label = 'copy';
        $copy->attach(new Token('n', 'g9'));
        $out[] = [$s->count(), $copy->count(), $s->label, $copy->label];
        return $out;
    }
}

class SplObjectStorageSerialization extends SplBase
{
    public function run()
    {
        $s = new \SplObjectStorage();
        $a = new Token();
        $a->name = 'v1';
        $b = new Token();
        $s->attach($a, 'info');
        $s->attach($b, [1, 2]);
        $out = [];
        $out[] = serialize($s);
        $data = $s->__serialize();
        $out[] = [count($data), count($data[0]), $data[0][1], $data[0][3], $data[1]];
        $copy = unserialize(serialize($s));
        $out[] = $copy->count();
        $rows = [];
        foreach ($copy as $obj) {
            $rows[] = [get_class($obj), get_object_vars($obj), $copy[$obj]];
        }
        $out[] = $rows;
        $t = new Tagged();
        $t->label = 'changed';
        $t->attach(new Token('x', 'g'), 5);
        $out[] = serialize($t);
        $back = unserialize(serialize($t));
        $out[] = [get_class($back), $back->label, $back->count()];
        $out[] = $s->serialize();
        $fresh = new \SplObjectStorage();
        $out[] = self::attempt(fn() => $fresh->__unserialize([1]));
        $out[] = self::attempt(fn() => $fresh->__unserialize([[1], []]));
        $out[] = self::attempt(fn() => $fresh->__unserialize([[1, 2], []]));
        $out[] = self::attempt(fn() => $fresh->__unserialize([[new Token(), 2], 1]));
        $out[] = self::attempt(function () use ($fresh) {
            $fresh->__unserialize([[new Token(), 'ok'], []]);
            return $fresh->count();
        });
        return $out;
    }
}
