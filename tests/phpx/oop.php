<?php

namespace Cases;

interface Shape
{
    const SIDES_UNKNOWN = -1;

    public function area();
}

abstract class Base implements Shape
{
    protected $name;
    public static $created = 0;

    public function __construct($name)
    {
        $this->name = $name;
        static::$created++;
    }

    public function describe()
    {
        return $this->name . ' with area ' . $this->area() . ' (' . static::kind() . ')';
    }

    public static function kind()
    {
        return 'shape';
    }

    public static function make(...$args)
    {
        return new static(...$args);
    }
}

class Square extends Base
{
    private $side;

    public function __construct($side)
    {
        parent::__construct('square');
        $this->side = $side;
    }

    public function area()
    {
        return $this->side * $this->side;
    }

    public static function kind()
    {
        return 'square:' . parent::kind();
    }
}

class Magic
{
    private $data = [];

    public function __get($name)
    {
        return $this->data[$name] ?? "no $name";
    }

    public function __set($name, $value)
    {
        $this->data[$name] = strtoupper($value);
    }

    public function __isset($name)
    {
        return isset($this->data[$name]);
    }

    public function __call($method, $args)
    {
        return $method . '(' . implode(',', $args) . ')';
    }

    public static function __callStatic($method, $args)
    {
        return 'static ' . $method;
    }

    public function __toString()
    {
        return 'Magic[' . implode(',', array_keys($this->data)) . ']';
    }

    public function __invoke($x)
    {
        return $x * 2;
    }
}

class InsufficientFunds extends \RuntimeException
{
    public $amount;

    public function __construct($amount)
    {
        parent::__construct("short by $amount", 42);
        $this->amount = $amount;
    }
}

class Oop
{
    public function run()
    {
        $square = Square::make(3);
        $magic = new Magic();
        $magic->color = 'red';
        try {
            throw new InsufficientFunds(15);
        } catch (\RuntimeException $e) {
            $caught = [get_class($e), $e->getMessage(), $e->getCode(), $e->amount, $e instanceof InsufficientFunds];
        }
        return [
            $square->describe(),
            Base::$created,
            $square instanceof Shape,
            $square instanceof Base,
            Square::SIDES_UNKNOWN,
            $magic->color,
            $magic->size,
            isset($magic->color),
            isset($magic->size),
            $magic->paint('blue', 'green'),
            Magic::build(),
            (string) $magic,
            $magic(21),
            $caught,
        ];
    }
}
