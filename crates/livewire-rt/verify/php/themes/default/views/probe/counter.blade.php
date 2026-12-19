<div>
    <span id="count">{{ $count }}</span>
    <span id="name">{{ $name }}</span>
    <ul>
        @foreach ($items as $item)
            <li>{{ $item }}</li>
        @endforeach
    </ul>
</div>
