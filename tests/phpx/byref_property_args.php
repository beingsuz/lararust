<?php

namespace Cases;

class RefArr
{
    public static function set(&$array, $key, $value)
    {
        $keys = explode('.', $key);
        foreach ($keys as $i => $k) {
            if (count($keys) === 1) {
                break;
            }
            unset($keys[$i]);
            if (!isset($array[$k]) || !is_array($array[$k])) {
                $array[$k] = [];
            }
            $array = &$array[$k];
        }
        $array[array_shift($keys)] = $value;
        return $array;
    }

    public static function push(&$list, $item)
    {
        $list[] = $item;
    }
}

class RefRepo
{
    protected $items = [];
    public static $shared = [];

    public function set($key, $value)
    {
        RefArr::set($this->items, $key, $value);
    }

    public function add($item)
    {
        RefArr::push($this->items['list'], $item);
        RefArr::push(static::$shared, $item);
    }

    public function all()
    {
        return $this->items;
    }
}

class ByrefPropertyArgs
{
    public function run()
    {
        $repo = new RefRepo();
        $repo->set('app.name', 'Paymenter');
        $repo->set('app.providers', ['A', 'B']);
        $repo->set('cache', 'file');
        $repo->add('x');
        $local = [];
        RefArr::set($local, 'a.b.c', 1);
        return [$repo->all(), RefRepo::$shared, $local];
    }
}
