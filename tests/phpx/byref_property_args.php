<?php

namespace Cases;

function ref_data_set(&$target, $key, $value)
{
    $segments = explode('.', $key);
    $last = array_pop($segments);
    foreach ($segments as $segment) {
        if (!isset($target[$segment])) {
            $target[$segment] = [];
        }
        $target = &$target[$segment];
    }
    $target[$last] = $value;
    return 'done';
}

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

    public function viaFunction()
    {
        ref_data_set($this->items, 'a.b', 'c');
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
        $holder = ['x' => 1];
        $status = ref_data_set($holder, 'deep.key', 'v');
        $repo2 = new RefRepo();
        $repo2->viaFunction();
        return [$repo->all(), RefRepo::$shared, $local, $holder, $status, $repo2->all()];
    }
}
