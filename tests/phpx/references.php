<?php

namespace Cases;

class References
{
    public $items = ['a' => 1];

    private function setPath(&$array, $path, $value)
    {
        $keys = explode('.', $path);
        $current = &$array;
        foreach ($keys as $key) {
            if (!isset($current[$key]) || !is_array($current[$key])) {
                $current[$key] = [];
            }
            $current = &$current[$key];
        }
        $current = $value;
    }

    public function run()
    {
        $config = ['db' => ['host' => 'x']];
        $this->setPath($config, 'db.port', 3306);
        $this->setPath($config, 'cache.redis.ttl', 60);
        $a = 1;
        $b = &$a;
        $b = 2;
        $list = [1, 2];
        $last = &$list[];
        $last = 3;
        $items = &$this->items;
        $items['b'] = 2;
        $row = ['n' => 0];
        $n = &$row['n'];
        $n++;
        return [$config, $a, $list, $this->items, $row];
    }
}
