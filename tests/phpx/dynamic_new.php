<?php

namespace Cases;

class BaseBag
{
    public function __construct(public array $items = [])
    {
    }

    public function unique()
    {
        return new static(array_values(array_unique($this->items)));
    }
}

class ModelBag extends BaseBag
{
    public function load($relation)
    {
        return 'loaded:' . $relation;
    }
}

class FakeModel
{
    protected static array $resolved = [];
    protected static string $collectionClass = ModelBag::class;

    public function newCollection(array $models = [])
    {
        static::$resolved[static::class] ??= static::$collectionClass;
        $collection = new static::$resolved[static::class]($models);
        return $collection;
    }
}

class DynamicNew
{
    public function run()
    {
        $bag = (new FakeModel())->newCollection(['a', 'a', 'b'])->unique();
        $name = ModelBag::class;
        $other = new $name(['z']);
        return [get_class($bag), $bag->load('settings'), $bag->items, get_class($other)];
    }
}
