<?php

namespace Cases;

class MagicBox
{
    protected $table = 'boxes';
    private $hidden = 'h';
    public $open = 'o';
    protected $attributes = [];

    public function __get($name)
    {
        return $this->attributes[$name] ?? "magic:$name";
    }

    public function __set($name, $value)
    {
        $this->attributes[$name] = $value;
    }

    public function __isset($name)
    {
        return isset($this->attributes[$name]);
    }

    public function __unset($name)
    {
        unset($this->attributes[$name]);
    }

    public function same(MagicBox $other)
    {
        return [$other->table, $other->hidden];
    }

    public function stored()
    {
        return [$this->table, $this->attributes];
    }
}

class PlainBox
{
    protected $secret = 's';
}

class PropertyAccess
{
    public function run()
    {
        $box = new MagicBox();
        $box->table = 'users';
        $out = [$box->table, $box->hidden, $box->open, isset($box->table), $box->same(new MagicBox()), $box->stored()];
        try {
            $out[] = (new PlainBox())->secret;
        } catch (\Error $e) {
            $out[] = get_class($e) . ': ' . $e->getMessage();
        }
        try {
            $plain = new PlainBox();
            $plain->secret = 'x';
        } catch (\Error $e) {
            $out[] = $e->getMessage();
        }
        $out[] = [property_exists($box, 'table'), property_exists(MagicBox::class, 'hidden'), property_exists($box, 'nope'), property_exists('Cases\\PlainBox', 'secret')];
        $key = 'open';
        unset($box->table, $box->$key);
        $out[] = [$box->table, isset($box->open), $box->stored()];
        return $out;
    }
}
